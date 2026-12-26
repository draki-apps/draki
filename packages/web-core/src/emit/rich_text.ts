import {
  StaticEvalError,
  matchHrefToRoute,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { applyWebStyles, emitLayoutAndTextStyleMethods, emitVisualStyleMethods } from "../style_emit.ts";
import { emitAppMessageExpr, emitPayloadAppMessageExpr } from "./actions.ts";
import type { EmitViewContext } from "./context.ts";
import { emitOwnedTextChildren } from "./messages.ts";
import {
  colorsEqual,
  emitWebColor,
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

function emitSpanExpr(spanNode: IrNode, ctx: EmitViewContext): string {
  const textExpr = emitOwnedTextChildren(spanNode.children, "Span", ctx);
  let expr = `draki_web_core::WebTextSpan::new(${textExpr})`;

  const lightColor = readColor(spanNode.props, "color", "Span");
  const darkColor = spanNode.dark?.props
    ? readColor(spanNode.dark.props, "color", "Span")
    : undefined;
  if (lightColor && darkColor && !colorsEqual(lightColor, darkColor)) {
    expr += `.color(if theme_mode.is_dark() { ${emitWebColor(darkColor)} } else { ${emitWebColor(lightColor)} })`;
  } else if (lightColor) {
    expr += `.color(${emitWebColor(lightColor)})`;
  } else if (darkColor) {
    expr += `.style(if theme_mode.is_dark() { draki_web_core::WebStyle::new().text_color(${emitWebColor(darkColor)}) } else { draki_web_core::WebStyle::new() })`;
  }

  const weight = readString(spanNode.props, "weight", "Span");
  if (weight && BOLD_WEIGHTS.has(weight)) expr += ".bold()";
  if (readString(spanNode.props, "font_style", "Span") === "italic") expr += ".italic()";
  if (readString(spanNode.props, "font_family", "Span") === "__monospace__") expr += ".code()";
  if (readBool(spanNode.props, "underline", "Span") === true) expr += ".underline()";
  if (readBool(spanNode.props, "strikethrough", "Span") === true) expr += ".strikethrough()";

  const extraStyleMethods = [
    ...emitLayoutAndTextStyleMethods(spanNode.props, "Span", "none"),
    ...emitVisualStyleMethods(
      Object.fromEntries(Object.entries(spanNode.props).filter(([k]) => k !== "color")),
      "Span",
    ),
  ];
  if (extraStyleMethods.length > 0) {
    expr += `.style(draki_web_core::WebStyle::new()${extraStyleMethods.join("")})`;
  }

  return expr;
}

function emitInteractiveSpanNode(
  spanNode: IrNode,
  onLinkClick: IrValue | undefined,
  ctx: EmitViewContext,
): string {
  const textExpr = emitOwnedTextChildren(spanNode.children, "Span", ctx);
  const href = readString(spanNode.props, "href", "Span");
  const clickMsg = resolveSpanClickMessage(spanNode, onLinkClick, ctx);

  let base: string;
  if (href) {
    base = `draki_web_core::web_anchor(${escapeRustString(href)}, vec![draki_web_core::text(${textExpr})])`;
    if (clickMsg) base += `.on_click(${clickMsg})`;
  } else {
    base = `draki_web_core::text(${textExpr})`;
    if (clickMsg) base += `.on_click(${clickMsg})`;
  }
  return applyWebStyles(base, spanNode, ctx);
}

/** Emits a `draki_web_core::rich_text(vec![...])` expression for `<RichText>`. */
export function emitRichText(node: IrNode, ctx: EmitViewContext): string {
  const onLinkClick = node.props.on_link_click;
  const hasInteractiveSpan = node.children.some(
    (c) =>
      c.kind === "node" &&
      c.node.tag === "Span" &&
      (Boolean(c.node.props.href) || Boolean(c.node.props.on_press)),
  );

  if (hasInteractiveSpan) {
    const childExprs: string[] = [];
    for (const child of node.children) {
      if (child.kind !== "node") {
        childExprs.push(`draki_web_core::text(${emitOwnedTextChildren([child], "RichText", ctx)})`);
        continue;
      }
      if (child.node.tag !== "Span") {
        throw new StaticEvalError(`<RichText> expected <Span> child, got <${child.node.tag}>.`, {
          tag: "RichText",
        });
      }
      childExprs.push(emitInteractiveSpanNode(child.node, onLinkClick, ctx));
    }
    const base = `draki_web_core::web_html("p", vec![${childExprs.join(", ")}])`;
    return applyWebStyles(base, node, ctx, { axisMode: "text" });
  }

  const spanExprs: string[] = [];
  for (const child of node.children) {
    if (child.kind !== "node") {
      const textExpr = emitOwnedTextChildren([child], "RichText", ctx);
      spanExprs.push(`draki_web_core::WebTextSpan::new(${textExpr})`);
      continue;
    }
    if (child.node.tag !== "Span") {
      throw new StaticEvalError(`<RichText> expected <Span> child, got <${child.node.tag}>.`, {
        tag: "RichText",
      });
    }
    spanExprs.push(emitSpanExpr(child.node, ctx));
  }

  const base = `draki_web_core::rich_text(vec![${spanExprs.join(", ")}])`;
  return applyWebStyles(base, node, ctx, { axisMode: "text" });
}
