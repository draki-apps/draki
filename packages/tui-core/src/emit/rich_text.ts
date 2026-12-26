import {
  StaticEvalError,
  matchHrefToRoute,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { applyTuiStyles } from "../style_emit.ts";
import { emitAppMessageExpr, emitPayloadAppMessageExpr } from "./actions.ts";
import type { EmitViewContext } from "./context.ts";
import { emitOwnedTextChildren } from "./messages.ts";
import {
  colorsEqual,
  emitTuiColor,
  escapeRustString,
  readBool,
  readColor,
  readString,
} from "./primitives.ts";

const BOLD_WEIGHTS = new Set(["semibold", "bold", "extrabold", "black"]);

function resolveSpanClickMessage(
  spanNode: IrNode,
  richTextOnLinkClick: IrValue | undefined,
  ctx: EmitViewContext,
): string | null {
  if (spanNode.props.on_press) {
    return emitAppMessageExpr(spanNode.props.on_press, "Span", "onClick", ctx);
  }
  const href = readString(spanNode.props, "href", "Span");
  if (!href) return null;

  if (richTextOnLinkClick) {
    return emitPayloadAppMessageExpr(
      richTextOnLinkClick,
      "RichText",
      "onLinkClick",
      ctx,
      `${escapeRustString(href)}.to_string()`,
    );
  }

  if (href.startsWith("/")) {
    const matched = matchHrefToRoute(href, ctx.mode.pages);
    if (!matched) {
      throw new StaticEvalError(`<Span href="${href}"> does not match any route in app/.`, {
        tag: "Span",
        prop: "href",
      });
    }
    return `AppMessage::Router(RouterMessage::Push(Location::parse(${escapeRustString(href)})))`;
  }

  return null;
}

function emitSpanExpr(
  spanNode: IrNode,
  onLinkClick: IrValue | undefined,
  ctx: EmitViewContext,
): string {
  const textExpr = emitOwnedTextChildren(spanNode.children, "Span", ctx);
  let expr = `draki_tui_core::TuiSpan::new(${textExpr})`;

  const lightColor = readColor(spanNode.props, "color", "Span");
  const darkColor = spanNode.dark?.props
    ? readColor(spanNode.dark.props, "color", "Span")
    : undefined;
  if (lightColor && darkColor && !colorsEqual(lightColor, darkColor)) {
    expr += `.fg(if theme_mode.is_dark() { ${emitTuiColor(darkColor)} } else { ${emitTuiColor(lightColor)} })`;
  } else if (darkColor && !lightColor) {
    expr += `.fg(if theme_mode.is_dark() { ${emitTuiColor(darkColor)} } else { draki_tui_core::TuiColor::Reset })`;
  } else if (lightColor) {
    expr += `.fg(${emitTuiColor(lightColor)})`;
  }

  const lightBg = readColor(spanNode.props, "bg", "Span");
  const darkBg = spanNode.dark?.props
    ? readColor(spanNode.dark.props, "bg", "Span")
    : undefined;
  if (lightBg && darkBg && !colorsEqual(lightBg, darkBg)) {
    expr += `.bg(if theme_mode.is_dark() { ${emitTuiColor(darkBg)} } else { ${emitTuiColor(lightBg)} })`;
  } else if (darkBg && !lightBg) {
    expr += `.bg(if theme_mode.is_dark() { ${emitTuiColor(darkBg)} } else { draki_tui_core::TuiColor::Reset })`;
  } else if (lightBg) {
    expr += `.bg(${emitTuiColor(lightBg)})`;
  }

  const weight = readString(spanNode.props, "weight", "Span");
  if (weight && BOLD_WEIGHTS.has(weight)) expr += ".bold(true)";
  if (readString(spanNode.props, "font_style", "Span") === "italic") expr += ".italic(true)";
  if (readBool(spanNode.props, "underline", "Span") === true) expr += ".underline(true)";
  if (readBool(spanNode.props, "strikethrough", "Span") === true) expr += ".strikethrough(true)";

  const clickMsg = resolveSpanClickMessage(spanNode, onLinkClick, ctx);
  if (clickMsg) {
    expr += `.on_press(${clickMsg})`;
  }
  return expr;
}

/** Emits a `draki_tui_core::rich_text(vec![...])` expression for `<RichText>`. */
export function emitRichText(node: IrNode, ctx: EmitViewContext): string {
  const onLinkClick = node.props.on_link_click;
  const spanExprs: string[] = [];

  for (const child of node.children) {
    if (child.kind !== "node") {
      const textExpr = emitOwnedTextChildren([child], "RichText", ctx);
      spanExprs.push(`draki_tui_core::TuiSpan::new(${textExpr})`);
      continue;
    }
    if (child.node.tag !== "Span") {
      throw new StaticEvalError(`<RichText> expected <Span> child, got <${child.node.tag}>.`, {
        tag: "RichText",
      });
    }
    spanExprs.push(emitSpanExpr(child.node, onLinkClick, ctx));
  }

  const base = `draki_tui_core::rich_text(vec![${spanExprs.join(", ")}])`;
  return applyTuiStyles(base, node, ctx);
}
