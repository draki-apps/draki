import {
  StaticEvalError,
  resolvePluginNodeEmitter,
  type IrNode,
} from "@draki/core";
import { emitChart } from "./chart_emit.ts";
import { emitButton, emitLink } from "./emit/button.ts";
import { emitContainer } from "./emit/container.ts";
import {
  IcedStylePool,
  analyzeNodeAnimations,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  emitColorLerpHelper,
  emitCssTransformParserHelper,
  emitHexColorParserHelper,
  emitIcedCompactDevToolsHelpers,
  emitImagePoolConstants,
  emitSvgPoolConstants,
  irNodeHasDynamicColor,
  irNodeHasDynamicTransformString,
  minifySvgXml,
  wrapIcedTrackedNode,
  type EmitViewContext,
  type TrackedIcedTextInfo,
  type TreeAnimAnalysis,
  type ViewMode,
} from "./emit/context.ts";
import { wrapWithDynamicTransform } from "./emit/dynamic_style.ts";
import { createViewHoistPool } from "./emit/hoist.ts";
import {
  IcedViewOutliner,
  OUTLINE_ROOT_THRESHOLD,
  SHORTCUT_OUTLINE_CHUNK_SIZE,
  SHORTCUT_OUTLINE_THRESHOLD,
  STATE_BOX_LOCAL_FIELD_THRESHOLD,
  emitIcedOutlineClosureHelper,
  estimateIrNodeWeight,
  shouldBoxStateUnit,
  type OutlinerParamSpec,
} from "./emit/outline.ts";
import { emitIrExpr } from "./emit/expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitTextChildren,
  normalizeTextChildren,
} from "./emit/messages.ts";
import { createIcedEmitHelpers } from "./emit/plugin_helpers.ts";
import { assertIdent, escapeRustString, readString } from "./emit/primitives.ts";
import { emitRichText } from "./emit/rich_text.ts";
import {
  emitDivider,
  emitForIterExpr,
  emitInput,
  emitProgress,
  emitRadio,
  emitScrollArea,
  emitSelect,
  emitShowStandalone,
  emitSlider,
  emitSpacer,
  emitStack,
  emitText,
  emitToggleControl,
} from "./emit/widgets_basic.ts";
import {
  emitFloat,
  emitOpaque,
  emitPaneGrid,
  emitTable,
} from "./emit/widgets_native.ts";
import {
  emitComboBox,
  emitGrid,
  emitImage,
  emitMarkdown,
  emitMotion,
  emitMouseArea,
  emitPin,
  emitQrCode,
  emitStackOverlay,
  emitSvg,
  emitTextEditor,
  emitTooltip,
  emitVerticalSlider,
} from "./emit/widgets_rich.ts";
import { emitLottie } from "./lottie_emit.ts";

export {
  IcedStylePool,
  IcedViewOutliner,
  OUTLINE_ROOT_THRESHOLD,
  SHORTCUT_OUTLINE_CHUNK_SIZE,
  SHORTCUT_OUTLINE_THRESHOLD,
  STATE_BOX_LOCAL_FIELD_THRESHOLD,
  analyzeNodeAnimations,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  createViewHoistPool,
  emitColorLerpHelper,
  emitCssTransformParserHelper,
  emitHexColorParserHelper,
  emitIcedCompactDevToolsHelpers,
  emitIcedOutlineClosureHelper,
  emitImagePoolConstants,
  emitSvgPoolConstants,
  emitTextChildren,
  estimateIrNodeWeight,
  irNodeHasDynamicColor,
  irNodeHasDynamicTransformString,
  minifySvgXml,
  shouldBoxStateUnit,
  type EmitViewContext,
  type OutlinerParamSpec,
  type TreeAnimAnalysis,
  type ViewMode,
};

export function emitNode(node: IrNode, ctx: EmitViewContext): string {
  let expr: string;
  switch (node.tag) {
    case "Container": expr = emitContainer(node, ctx, emitNode); break;
    case "Column": expr = emitStack(node, "Column", ctx, emitNode); break;
    case "Row": expr = emitStack(node, "Row", ctx, emitNode); break;
    case "Text": expr = emitText(node, ctx); break;
    case "RichText": expr = emitRichText(node, ctx); break;
    case "Button": expr = emitButton(node, ctx, emitNode); break;
    case "Svg": expr = emitSvg(node, ctx); break;
    case "Motion": expr = emitMotion(node, ctx, emitNode); break;
    case "ScrollArea": expr = emitScrollArea(node, ctx, emitNode); break;
    case "Spacer": expr = emitSpacer(node, ctx); break;
    case "Divider": expr = emitDivider(node); break;
    case "Input": expr = emitInput(node, ctx); break;
    case "Checkbox": expr = emitToggleControl(node, "Checkbox", ctx); break;
    case "Switch": expr = emitToggleControl(node, "Switch", ctx); break;
    case "Slider": expr = emitSlider(node, ctx); break;
    case "Progress": expr = emitProgress(node, ctx); break;
    case "Select": expr = emitSelect(node, ctx); break;
    case "Radio": expr = emitRadio(node, ctx); break;
    case "Tooltip": expr = emitTooltip(node, ctx, emitNode); break;
    case "Image": expr = emitImage(node, ctx); break;
    case "Markdown": expr = emitMarkdown(node, ctx); break;
    case "Stack": expr = emitStackOverlay(node, ctx, emitNode); break;
    case "Grid": expr = emitGrid(node, ctx, emitNode); break;
    case "Pin": expr = emitPin(node, ctx, emitNode); break;
    case "VerticalSlider": expr = emitVerticalSlider(node, ctx); break;
    case "MouseArea": expr = emitMouseArea(node, ctx, emitNode); break;
    case "QrCode": expr = emitQrCode(node, ctx); break;
    case "TextEditor": expr = emitTextEditor(node, ctx); break;
    case "ComboBox": expr = emitComboBox(node, ctx); break;
    case "Opaque": expr = emitOpaque(node, ctx, emitNode); break;
    case "Float": expr = emitFloat(node, ctx, emitNode); break;
    case "Table": expr = emitTable(node, ctx, emitNode); break;
    case "PaneGrid": expr = emitPaneGrid(node, ctx, emitNode); break;
    case "Chart": expr = emitChart(node, ctx); break;
    case "Lottie": expr = emitLottie(node, ctx); break;
    case "For":
      expr = `iced::widget::Column::new().extend(${emitForIterExpr(node, ctx, emitNode)})`;
      break;
    case "Show": expr = emitShowStandalone(node, ctx, emitNode); break;
    case "Link": expr = emitLink(node, ctx, emitNode); break;
    case "Slot": {
      if (ctx.mode.kind !== "routed_layout") {
        throw new StaticEvalError(`{children} slot is only supported inside layout.tsx.`);
      }
      const slotName = readString(node.props, "name", "Slot") ?? "children";
      expr = assertIdent(slotName, "slot name");
      break;
    }
    default: {
      const pluginExpr = resolvePluginNodeEmitter(
        "iced",
        node,
        createIcedEmitHelpers(ctx, emitNode),
      );
      if (pluginExpr !== undefined) {
        expr = pluginExpr;
        break;
      }
      throw new StaticEvalError(
        `Primitive <${node.tag}> is not supported by @draki/iced-core. ` +
          `Use standard widgets from "@draki/core", Iced widgets from "@draki/iced-core", or install a Draki compiler plugin.`,
        { tag: node.tag },
      );
    }
  }

  if (node.props.animate?.kind === "string" && node.props.animate.value === "bounce") {
    expr = `iced::widget::container(${expr}).padding(iced::Padding { top: 6.0 - anim.bounce_offset(), bottom: anim.bounce_offset(), left: 0.0, right: 0.0 })`;
  }

  expr = wrapWithDynamicTransform(expr, node, ctx);

  if (
    ctx.devtools &&
    node.debug?.uid !== undefined &&
    node.tag !== "Slot" &&
    node.tag !== "Show" &&
    node.tag !== "For"
  ) {
    const loopKeyClosure = emitTrackedLoopKeyClosure(ctx);
    return wrapIcedTrackedNode(
      expr,
      node,
      ctx,
      loopKeyClosure,
      resolveTrackedNodeText(node, ctx),
    );
  }

  return expr;
}

function emitTrackedLoopKeyClosure(ctx: EmitViewContext): string {
  const indices = ctx.loopIndexVars ?? [];
  const keyExprs = ctx.loopKeyExprs ?? [];
  if (indices.length === 0) return "|| None";
  const parts = indices.map((idxVar, i) => {
    const keyExpr = keyExprs[i];
    if (keyExpr) {
      return emitIrExpr(keyExpr, { ...ctx, hoistPool: undefined });
    }
    return idxVar;
  });
  if (parts.length === 1) {
    return `|| Some(format!("{}", ${parts[0]!}))`;
  }
  const fmt = parts.map(() => "{}").join(",");
  return `|| Some(format!(${JSON.stringify(fmt)}, ${parts.join(", ")}))`;
}

function toTrackedTextStringExpr(inner: string): string {
  const trimmed = inner.trim();
  if (/^&[A-Za-z_][A-Za-z0-9_.]*$/.test(trimmed)) {
    return `${trimmed.slice(1)}.to_string()`;
  }
  return `(${trimmed}).to_string()`;
}

function resolveTrackedNodeText(node: IrNode, ctx: EmitViewContext): TrackedIcedTextInfo {
  if (
    (node.tag === "Text" || node.tag === "Button" || node.tag === "Link") &&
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
    const inner = emitTextChildren(node.children, node.tag, ctx);
    return { kind: "dynamic", closure: `|| Some(${toTrackedTextStringExpr(inner)})` };
  }
  if (node.tag === "Input" && node.props.value) {
    const secure = node.props.secure;
    if (secure) {
      if (secure.kind === "boolean") {
        if (secure.value) return { kind: "none" };
      } else {
        const secureCond = emitBoolExpr(secure, ctx, "secure");
        const valStrExpr =
          node.props.value.kind === "string"
            ? `${escapeRustString(node.props.value.value)}.to_string()`
            : toTrackedTextStringExpr(emitAsStrExpr(node.props.value, ctx));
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
      closure: `|| Some(${toTrackedTextStringExpr(emitAsStrExpr(node.props.value, ctx))})`,
    };
  }
  return { kind: "none" };
}

export function emitTrackedNodeTextClosure(node: IrNode, ctx: EmitViewContext): string {
  const info = resolveTrackedNodeText(node, ctx);
  if (info.kind === "none") return "|| None";
  if (info.kind === "static") return `|| Some(${info.literal}.to_string())`;
  return info.closure;
}
