import { StaticEvalError, resolvePluginNodeEmitter, type IrNode } from "@draki/core";
import { emitChart } from "./chart_emit.ts";
import {
  ViewIdCounter,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  emitImagePoolConstants,
  emitSvgPoolConstants,
  type EmitViewContext,
  type ViewMode,
} from "./emit/context.ts";
import { createViewHoistPool } from "./emit/hoist.ts";
import { emitOwnedTextChildren } from "./emit/messages.ts";
import { createGpuiEmitHelpers } from "./emit/plugin_helpers.ts";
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
import {
  emitGpuiBadge,
  emitGpuiButton,
  emitGpuiGlass,
  emitGpuiInput,
  emitGpuiMarkdown,
  emitGpuiResizable,
  emitGpuiSidebar,
  emitGpuiSurface,
  emitGpuiSwitch,
  emitGpuiTab,
  emitGpuiTabBar,
} from "./emit/widgets_gpui.ts";

export {
  ViewIdCounter,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  createViewHoistPool,
  emitImagePoolConstants,
  emitOwnedTextChildren,
  emitSvgPoolConstants,
  type EmitViewContext,
  type ViewMode,
};

/** Emits a GPUI 0.3 / `gpui-component 1.1` `gpui::AnyElement` expression for any Draki IR node. */
export function emitGpuiNode(node: IrNode, ctx: EmitViewContext): string {
  switch (node.tag) {
    // Core layout & typography primitives
    case "Container": return emitContainer(node, ctx, emitGpuiNode);
    case "Column": return emitFlexStack(node, "Column", ctx, emitGpuiNode);
    case "Row": return emitFlexStack(node, "Row", ctx, emitGpuiNode);
    case "Stack": return emitStackOverlay(node, ctx, emitGpuiNode);
    case "Grid": return emitGrid(node, ctx, emitGpuiNode);
    case "ScrollArea": return emitScrollArea(node, ctx, emitGpuiNode);
    case "Divider": return emitDivider(node);
    case "Spacer": return emitSpacer(node);
    case "Text": return emitText(node, ctx);
    case "RichText": return emitRichText(node, ctx);
    case "Button": return emitButton(node, ctx, emitGpuiNode);
    case "Link": return emitLink(node, ctx, emitGpuiNode);
    case "Show": return emitShowStandalone(node, ctx, emitGpuiNode);
    case "For":
      return `gpui::div().flex().flex_col().children(${emitForVecExpr(node, ctx, emitGpuiNode)}).into_any_element()`;
    case "Slot": return emitSlot(node, ctx);
    case "Opaque": return emitOpaque(node, ctx, emitGpuiNode);
    case "Motion": return emitMotion(node, ctx, emitGpuiNode);

    // Core form & rich primitives
    case "Input": return emitInput(node, ctx);
    case "TextEditor": return emitTextEditor(node, ctx);
    case "Checkbox": return emitCheckbox(node, ctx);
    case "Switch": return emitSwitch(node, ctx);
    case "Slider": return emitSlider(node, ctx);
    case "Progress": return emitProgress(node, ctx);
    case "Select": return emitSelect(node, ctx);
    case "Radio": return emitRadio(node, ctx);
    case "Tooltip": return emitTooltip(node, ctx, emitGpuiNode);
    case "Image": return emitImage(node, ctx);
    case "Svg": return emitSvg(node, ctx);
    case "Markdown": return emitMarkdown(node, ctx);
    case "MouseArea": return emitMouseArea(node, ctx, emitGpuiNode);
    case "Table": return emitTable(node, ctx, emitGpuiNode);
    case "PaneGrid": return emitPaneGrid(node, ctx, emitGpuiNode);
    case "ComboBox": return emitComboBox(node, ctx);
    case "QrCode": return emitQrCode(node, ctx);
    case "Chart": return emitChart(node, ctx);

    // GPUI-specific primitives (@draki/gpui-core)
    case "GpuiGlass": return emitGpuiGlass(node, ctx, emitGpuiNode);
    case "GpuiSurface": return emitGpuiSurface(node, ctx, emitGpuiNode);
    case "GpuiSidebar": return emitGpuiSidebar(node, ctx, emitGpuiNode);
    case "GpuiTabBar": return emitGpuiTabBar(node, ctx, emitGpuiNode);
    case "GpuiTab": return emitGpuiTab(node, ctx, emitGpuiNode);
    case "GpuiResizable": return emitGpuiResizable(node, ctx, emitGpuiNode);
    case "GpuiInput": return emitGpuiInput(node, ctx);
    case "GpuiButton": return emitGpuiButton(node, ctx, emitGpuiNode);
    case "GpuiBadge": return emitGpuiBadge(node, ctx, emitGpuiNode);
    case "GpuiSwitch": return emitGpuiSwitch(node, ctx);
    case "GpuiMarkdown": return emitGpuiMarkdown(node, ctx);

    default: {
      const pluginExpr = resolvePluginNodeEmitter(
        "gpui",
        node,
        createGpuiEmitHelpers(ctx, emitGpuiNode),
      );
      if (pluginExpr !== undefined) {
        return pluginExpr;
      }
      throw new StaticEvalError(
        `Primitive <${node.tag}> is not supported by @draki/gpui-core. ` +
          `Use standard widgets from "@draki/core", GPUI widgets from "@draki/gpui-core", or install a Draki compiler plugin.`,
        { tag: node.tag },
      );
    }
  }
}
