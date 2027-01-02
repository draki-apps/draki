import {
  StaticEvalError,
  resolvePluginNodeEmitter,
  type IrNode,
} from "@draki/core";
import { emitChart } from "./chart_emit.ts";
import { emitLottie, emitLottiePoolConstants } from "./lottie_emit.ts";
import {
  ViewIdCounter,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  emitGpuiCompactDevToolsHelpers,
  emitImagePoolConstants,
  emitSvgPoolConstants,
  minifySvgXml,
  wrapGpuiTrackedNode,
  type EmitViewContext,
  type TrackedTextInfo,
  type ViewMode,
} from "./emit/context.ts";
import { createViewHoistPool } from "./emit/hoist.ts";
import {
  GpuiViewOutliner,
  OUTLINE_ROOT_THRESHOLD,
  SHORTCUT_OUTLINE_CHUNK_SIZE,
  SHORTCUT_OUTLINE_THRESHOLD,
  STATE_BOX_LOCAL_FIELD_THRESHOLD,
  emitGpuiOutlineClosureHelper,
  estimateIrNodeWeight,
  shouldBoxStateUnit,
  type OutlinerParamSpec,
} from "./emit/outline.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitOwnedTextChildren,
  normalizeTextChildren,
} from "./emit/messages.ts";
import { escapeRustString } from "./emit/primitives.ts";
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
  GpuiViewOutliner,
  OUTLINE_ROOT_THRESHOLD,
  SHORTCUT_OUTLINE_CHUNK_SIZE,
  SHORTCUT_OUTLINE_THRESHOLD,
  STATE_BOX_LOCAL_FIELD_THRESHOLD,
  ViewIdCounter,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  createViewHoistPool,
  emitGpuiCompactDevToolsHelpers,
  emitGpuiOutlineClosureHelper,
  emitImagePoolConstants,
  emitLottiePoolConstants,
  emitOwnedTextChildren,
  emitSvgPoolConstants,
  estimateIrNodeWeight,
  minifySvgXml,
  shouldBoxStateUnit,
  type EmitViewContext,
  type OutlinerParamSpec,
  type ViewMode,
};

/** Emits a GPUI 0.3 / `gpui-component 1.1` `gpui::AnyElement` expression for any Draki IR node. */
export function emitGpuiNode(node: IrNode, ctx: EmitViewContext): string {
  let expr: string;
  switch (node.tag) {
    // Core layout & typography primitives
    case "Container": expr = emitContainer(node, ctx, emitGpuiNode); break;
    case "Column": expr = emitFlexStack(node, "Column", ctx, emitGpuiNode); break;
    case "Row": expr = emitFlexStack(node, "Row", ctx, emitGpuiNode); break;
    case "Stack": expr = emitStackOverlay(node, ctx, emitGpuiNode); break;
    case "Grid": expr = emitGrid(node, ctx, emitGpuiNode); break;
    case "ScrollArea": expr = emitScrollArea(node, ctx, emitGpuiNode); break;
    case "Divider": expr = emitDivider(node); break;
    case "Spacer": expr = emitSpacer(node); break;
    case "Text": expr = emitText(node, ctx); break;
    case "RichText": expr = emitRichText(node, ctx); break;
    case "Button": expr = emitButton(node, ctx, emitGpuiNode); break;
    case "Link": expr = emitLink(node, ctx, emitGpuiNode); break;
    case "Show": expr = emitShowStandalone(node, ctx, emitGpuiNode); break;
    case "For":
      expr = `gpui::div().flex().flex_col().children(${emitForVecExpr(node, ctx, emitGpuiNode)}).into_any_element()`;
      break;
    case "Slot": expr = emitSlot(node, ctx); break;
    case "Opaque": expr = emitOpaque(node, ctx, emitGpuiNode); break;
    case "Motion": expr = emitMotion(node, ctx, emitGpuiNode); break;

    // Core form & rich primitives
    case "Input": expr = emitInput(node, ctx); break;
    case "TextEditor": expr = emitTextEditor(node, ctx); break;
    case "Checkbox": expr = emitCheckbox(node, ctx); break;
    case "Switch": expr = emitSwitch(node, ctx); break;
    case "Slider": expr = emitSlider(node, ctx); break;
    case "Progress": expr = emitProgress(node, ctx); break;
    case "Select": expr = emitSelect(node, ctx); break;
    case "Radio": expr = emitRadio(node, ctx); break;
    case "Tooltip": expr = emitTooltip(node, ctx, emitGpuiNode); break;
    case "Image": expr = emitImage(node, ctx); break;
    case "Svg": expr = emitSvg(node, ctx); break;
    case "Markdown": expr = emitMarkdown(node, ctx); break;
    case "MouseArea": expr = emitMouseArea(node, ctx, emitGpuiNode); break;
    case "Table": expr = emitTable(node, ctx, emitGpuiNode); break;
    case "PaneGrid": expr = emitPaneGrid(node, ctx, emitGpuiNode); break;
    case "ComboBox": expr = emitComboBox(node, ctx); break;
    case "QrCode": expr = emitQrCode(node, ctx); break;
    case "Chart": expr = emitChart(node, ctx); break;
    case "Lottie": expr = emitLottie(node, ctx); break;

    // GPUI-specific primitives (@draki/gpui-core)
    case "GpuiGlass": expr = emitGpuiGlass(node, ctx, emitGpuiNode); break;
    case "GpuiSurface": expr = emitGpuiSurface(node, ctx, emitGpuiNode); break;
    case "GpuiSidebar": expr = emitGpuiSidebar(node, ctx, emitGpuiNode); break;
    case "GpuiTabBar": expr = emitGpuiTabBar(node, ctx, emitGpuiNode); break;
    case "GpuiTab": expr = emitGpuiTab(node, ctx, emitGpuiNode); break;
    case "GpuiResizable": expr = emitGpuiResizable(node, ctx, emitGpuiNode); break;
    case "GpuiInput": expr = emitGpuiInput(node, ctx); break;
    case "GpuiButton": expr = emitGpuiButton(node, ctx, emitGpuiNode); break;
    case "GpuiBadge": expr = emitGpuiBadge(node, ctx, emitGpuiNode); break;
    case "GpuiSwitch": expr = emitGpuiSwitch(node, ctx); break;
    case "GpuiMarkdown": expr = emitGpuiMarkdown(node, ctx); break;

    default: {
      const pluginExpr = resolvePluginNodeEmitter(
        "gpui",
        node,
        createGpuiEmitHelpers(ctx, emitGpuiNode),
      );
      if (pluginExpr !== undefined) {
        expr = pluginExpr;
        break;
      }
      throw new StaticEvalError(
        `Primitive <${node.tag}> is not supported by @draki/gpui-core. ` +
          `Use standard widgets from "@draki/core", GPUI widgets from "@draki/gpui-core", or install a Draki compiler plugin.`,
        { tag: node.tag },
      );
    }
  }

  if (
    ctx.devtools &&
    node.debug?.uid !== undefined &&
    node.tag !== "Slot" &&
    node.tag !== "Show" &&
    node.tag !== "For"
  ) {
    return wrapGpuiTrackedNode(expr, node, ctx, resolveGpuiTrackedNodeText(node, ctx));
  }

  return expr;
}

function resolveGpuiTrackedNodeText(node: IrNode, ctx: EmitViewContext): TrackedTextInfo {
  if (
    (node.tag === "Text" ||
      node.tag === "Button" ||
      node.tag === "Link" ||
      node.tag === "GpuiButton" ||
      node.tag === "GpuiBadge" ||
      node.tag === "GpuiTab") &&
    node.children.length > 0 &&
    !node.children.some((c) => c.kind === "node")
  ) {
    const norm = normalizeTextChildren(node.children);
    if (norm.length === 0) {
      return { kind: "static", literal: '""' };
    }
    if (norm.length === 1 && norm[0]!.kind === "text") {
      return { kind: "static", literal: escapeRustString(norm[0]!.value) };
    }
    const inner = emitOwnedTextChildren(node.children, node.tag, ctx);
    return { kind: "dynamic", closure: `|| Some((${inner}).to_string())` };
  }
  if ((node.tag === "Input" || node.tag === "GpuiInput") && node.props.value) {
    const secure = node.props.secure;
    if (secure) {
      if (secure.kind === "boolean") {
        if (secure.value) return { kind: "none" };
      } else {
        const secureCond = emitBoolExpr(secure, ctx, "secure");
        const valStrExpr =
          node.props.value.kind === "string"
            ? `${escapeRustString(node.props.value.value)}.to_string()`
            : `(${emitAsStrExpr(node.props.value, ctx)}).to_string()`;
        return {
          kind: "dynamic",
          closure: `|| if ${secureCond} { None } else { Some(${valStrExpr}) }`,
        };
      }
    }
    if (node.props.value.kind === "string") {
      return { kind: "static", literal: escapeRustString(node.props.value.value) };
    }
    return {
      kind: "dynamic",
      closure: `|| Some((${emitAsStrExpr(node.props.value, ctx)}).to_string())`,
    };
  }
  return { kind: "none" };
}

export function emitGpuiTrackedNodeTextClosure(node: IrNode, ctx: EmitViewContext): string {
  const info = resolveGpuiTrackedNodeText(node, ctx);
  if (info.kind === "none") return "|| None";
  if (info.kind === "static") return `|| Some(${info.literal}.to_string())`;
  return info.closure;
}
