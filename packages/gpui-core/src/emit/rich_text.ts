import {
  StaticEvalError,
  matchHrefToRoute,
  type IrChild,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { applyGpuiStyles } from "../style_emit.ts";
import { emitAppMessageExpr, emitPayloadAppMessageExpr } from "./actions.ts";
import { allocElementIdExpr, type EmitViewContext } from "./context.ts";
import { emitIrExpr, emitStatePathExpr, resolveUiStateField } from "./expr.ts";
import { STRING_RETURN_OPS } from "../ops_emit.ts";
import {
  emitOwnedTextChildren,
  emitRouteTextExpr,
  normalizeTextChildren,
} from "./messages.ts";
import {
  assertIdent,
  colorsEqual,
  emitGpuiColor,
  emitGpuiFontWeight,
  escapeRustString,
  loopItemExpr,
  readBool,
  readColor,
  readString,
} from "./primitives.ts";

/** Per-binding byte allowance used to pre-size dynamic `<RichText>` buffers. */
const RICH_TEXT_DYNAMIC_SEGMENT_BYTES = 16;

/**
 * Returns a borrowed `&str` expression for a dynamic `<RichText>` child whose Rust type is
 * statically known to be string-like, so it can be `push_str`-ed without allocating.
 */
function emitRichTextStrRef(child: IrChild, ctx: EmitViewContext): string | undefined {
  switch (child.kind) {
    case "state": {
      const info = resolveUiStateField(
        child.path,
        ctx,
        child.source,
        child.index_var,
        child.key_expr,
      );
      const code = emitStatePathExpr(child.path, ctx, child.source, child.index_var, child.key_expr);
      if (info?.fieldKind === "text_editor") return `${code}.text()`;
      if (info?.fieldKind !== "string") return undefined;
      return info.isScoped ? code : `AsRef::<str>::as_ref(&${code})`;
    }
    case "param":
      return `params.${assertIdent(child.name, "route param")}`;
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return emitRouteTextExpr(child);
    case "expr": {
      if (child.expr.kind !== "op_call" || !STRING_RETURN_OPS.has(child.expr.op)) return undefined;
      const code = emitIrExpr(child.expr, ctx);
      if (ctx.hoistPool?.isHoistedIdent(code)) return undefined;
      return `&${code}`;
    }
    default:
      return undefined;
  }
}

/** Returns a `Display` expression for a dynamic `<RichText>` child of unknown / non-string type. */
function emitRichTextDisplayExpr(
  child: IrChild,
  tag: "RichText" | "Span",
  ctx: EmitViewContext,
): string {
  switch (child.kind) {
    case "state":
      return emitStatePathExpr(child.path, ctx, child.source, child.index_var, child.key_expr);
    case "loop_item":
      return loopItemExpr(child.var_name, child.path);
    case "loop_index":
      return assertIdent(child.var_name, "loop index");
    case "expr":
      return emitIrExpr(child.expr, ctx);
    default:
      throw new StaticEvalError(`<${tag}> cannot contain nested widget node.`);
  }
}

/** Emits `write!(buf, ...)` with plain identifiers inlined (`clippy::uninlined_format_args`). */
function emitRichTextWrite(displayExpr: string): string {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(displayExpr)
    ? `let _ = write!(__draki_txt, "{${displayExpr}}");`
    : `let _ = write!(__draki_txt, "{}", ${displayExpr});`;
}

interface SpanStyleInfo {
  highlightExpr: string | null;
  usesDark: boolean;
  clickMsgExpr: string | null;
}

function resolveGpuiSpanClickMessage(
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

function buildHighlightStyle(
  spanNode: IrNode,
  richTextOnLinkClick: IrValue | undefined,
  ctx: EmitViewContext,
): SpanStyleInfo {
  const fields: string[] = [];
  let usesDark = false;

  const lightColor = readColor(spanNode.props, "color", "Span");
  const darkColor = spanNode.dark?.props
    ? readColor(spanNode.dark.props, "color", "Span")
    : undefined;
  if (lightColor && darkColor && !colorsEqual(lightColor, darkColor)) {
    usesDark = true;
    fields.push(
      `color: Some(if __draki_dark { ${emitGpuiColor(darkColor)} } else { ${emitGpuiColor(lightColor)} })`,
    );
  } else if (darkColor && !lightColor) {
    usesDark = true;
    fields.push(`color: if __draki_dark { Some(${emitGpuiColor(darkColor)}) } else { None }`);
  } else if (lightColor) {
    fields.push(`color: Some(${emitGpuiColor(lightColor)})`);
  }

  const lightBg = readColor(spanNode.props, "bg", "Span");
  const darkBg = spanNode.dark?.props
    ? readColor(spanNode.dark.props, "bg", "Span")
    : undefined;
  if (lightBg && darkBg && !colorsEqual(lightBg, darkBg)) {
    usesDark = true;
    fields.push(
      `background_color: Some(if __draki_dark { ${emitGpuiColor(darkBg)} } else { ${emitGpuiColor(lightBg)} })`,
    );
  } else if (darkBg && !lightBg) {
    usesDark = true;
    fields.push(
      `background_color: if __draki_dark { Some(${emitGpuiColor(darkBg)}) } else { None }`,
    );
  } else if (lightBg) {
    fields.push(`background_color: Some(${emitGpuiColor(lightBg)})`);
  }

  const weight = readString(spanNode.props, "weight", "Span");
  if (weight) {
    fields.push(`font_weight: Some(${emitGpuiFontWeight(weight, "Span")})`);
  }

  const fontStyle = readString(spanNode.props, "font_style", "Span");
  if (fontStyle === "italic") {
    fields.push("font_style: Some(gpui::FontStyle::Italic)");
  } else if (fontStyle === "normal") {
    fields.push("font_style: Some(gpui::FontStyle::Normal)");
  }

  if (readBool(spanNode.props, "underline", "Span") === true) {
    fields.push(
      "underline: Some(gpui::UnderlineStyle { thickness: gpui::px(1.0_f32), color: None, wavy: false })",
    );
  }
  if (readBool(spanNode.props, "strikethrough", "Span") === true) {
    fields.push(
      "strikethrough: Some(gpui::StrikethroughStyle { thickness: gpui::px(1.0_f32), color: None })",
    );
  }

  const clickMsgExpr = resolveGpuiSpanClickMessage(spanNode, richTextOnLinkClick, ctx);

  const highlightExpr =
    fields.length > 0
      ? `gpui::HighlightStyle { ${fields.join(", ")}, ..Default::default() }`
      : null;

  return { highlightExpr, usesDark, clickMsgExpr };
}

function isStaticTextChild(child: IrChild): boolean {
  if (child.kind === "text") return true;
  if (child.kind === "node" && child.node.tag === "Span") {
    return child.node.children.every((c) => c.kind === "text");
  }
  return false;
}

/** Emits GPUI 0.3 `StyledText` / `InteractiveText` with per-span `HighlightStyle` and link click dispatch. */
export function emitRichText(node: IrNode, ctx: EmitViewContext): string {
  const onLinkClick = node.props.on_link_click;
  const allStatic = node.children.every(isStaticTextChild);

  let textElementExpr: string;

  if (allStatic) {
    let fullText = "";
    let byteOffset = 0;
    let usesDark = false;
    const rawHighlights: Array<{ range: string; expr: string }> = [];
    const clickRanges: string[] = [];
    const clickMsgs: string[] = [];

    for (const child of node.children) {
      if (child.kind === "text") {
        fullText += child.value;
        byteOffset += Buffer.byteLength(child.value, "utf8");
        continue;
      }
      if (child.kind !== "node" || child.node.tag !== "Span") {
        throw new StaticEvalError(`<RichText> expected <Span> child.`, { tag: "RichText" });
      }
      const spanText = child.node.children
        .map((c) => (c.kind === "text" ? c.value : ""))
        .join("");
      const byteLen = Buffer.byteLength(spanText, "utf8");
      const start = byteOffset;
      const end = start + byteLen;
      fullText += spanText;
      byteOffset = end;
      if (byteLen === 0) continue;

      const styleInfo = buildHighlightStyle(child.node, onLinkClick, ctx);
      if (styleInfo.usesDark) usesDark = true;
      if (styleInfo.highlightExpr) {
        rawHighlights.push({ range: `${start}usize..${end}usize`, expr: styleInfo.highlightExpr });
      }
      if (styleInfo.clickMsgExpr) {
        clickRanges.push(`${start}usize..${end}usize`);
        clickMsgs.push(styleInfo.clickMsgExpr);
      }
    }

    // Hoist repeated `gpui::HighlightStyle` (`Copy`) literals occurring >= 3 times (e.g. Shiki code blocks).
    const styleCounts = new Map<string, number>();
    for (const h of rawHighlights) {
      styleCounts.set(h.expr, (styleCounts.get(h.expr) ?? 0) + 1);
    }
    const styleVars = new Map<string, string>();
    const styleLets: string[] = [];
    for (const [expr, cnt] of styleCounts.entries()) {
      if (cnt >= 3) {
        const varName = `__hs${styleVars.size}`;
        styleVars.set(expr, varName);
        styleLets.push(`let ${varName} = ${expr};`);
      }
    }
    const highlightEntries = rawHighlights.map(
      (h) => `(${h.range}, ${styleVars.get(h.expr) ?? h.expr})`,
    );

    const baseStyled =
      highlightEntries.length > 0
        ? `gpui::StyledText::new(${escapeRustString(fullText)}).with_highlights([${highlightEntries.join(", ")}])`
        : `gpui::StyledText::new(${escapeRustString(fullText)})`;

    const needsLocalDark = usesDark && !ctx.darkVarInScope;
    const prefixLets = [
      ...(needsLocalDark ? ["let __draki_dark = theme_mode.is_dark();"] : []),
      ...styleLets,
    ];
    const prefixBlock = prefixLets.length > 0 ? `${prefixLets.join(" ")} ` : "";

    if (clickMsgs.length > 0) {
      const idExpr = allocElementIdExpr("rtext", undefined, ctx);
      const rangesExpr =
        clickRanges.length === 1
          ? `std::iter::once(${clickRanges[0]!}).collect()`
          : `vec![${clickRanges.join(", ")}]`;
      textElementExpr = `{ ${prefixBlock}let __draki_app = cx.entity(); let __draki_msgs: Vec<AppMessage> = vec![${clickMsgs.join(", ")}]; gpui::InteractiveText::new(${idExpr}, ${baseStyled}).on_click(${rangesExpr}, move |__draki_idx, window, cx| { if let Some(__draki_msg) = __draki_msgs.get(__draki_idx).cloned() { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg, window, cx)); } }) }`;
    } else if (prefixLets.length > 0) {
      textElementExpr = `{ ${prefixLets.join(" ")} ${baseStyled} }`;
    } else {
      textElementExpr = baseStyled;
    }
  } else {
    const stmts: string[] = [];
    let usesDark = false;
    let highlightCount = 0;
    let linkCount = 0;
    let staticBytes = 0;
    let dynamicSegments = 0;
    let usesFmtWrite = false;

    const emitPushStr = (rawChildren: IrChild[], tag: "RichText" | "Span"): string => {
      const children = normalizeTextChildren(rawChildren);
      if (children.length === 0) return "";
      if (ctx.tooltipCaptures) {
        // Tooltip bodies capture owned values up-front; keep the generic owned-text path.
        for (const c of children) {
          if (c.kind === "text") staticBytes += Buffer.byteLength(c.value, "utf8");
          else dynamicSegments++;
        }
        if (children.length === 1 && children[0]!.kind === "text") {
          return `__draki_txt.push_str(${escapeRustString(children[0]!.value)});`;
        }
        const textExpr = emitOwnedTextChildren(children, tag, ctx);
        return `__draki_txt.push_str(AsRef::<str>::as_ref(&(${textExpr})));`;
      }
      const parts: string[] = [];
      for (const c of children) {
        if (c.kind === "text") {
          staticBytes += Buffer.byteLength(c.value, "utf8");
          parts.push(`__draki_txt.push_str(${escapeRustString(c.value)});`);
          continue;
        }
        dynamicSegments++;
        const strRef = emitRichTextStrRef(c, ctx);
        if (strRef) {
          parts.push(`__draki_txt.push_str(${strRef});`);
          continue;
        }
        const displayExpr = emitRichTextDisplayExpr(c, tag, ctx);
        usesFmtWrite = true;
        parts.push(emitRichTextWrite(displayExpr));
      }
      return parts.join(" ");
    };

    const pieceStmts: string[] = [];
    for (const child of node.children) {
      if (child.kind !== "node") {
        const pushStmt = emitPushStr([child], "RichText");
        if (pushStmt) pieceStmts.push(pushStmt);
        continue;
      }
      if (child.node.tag !== "Span") {
        throw new StaticEvalError(`<RichText> expected <Span> child, got <${child.node.tag}>.`, {
          tag: "RichText",
        });
      }
      const styleInfo = buildHighlightStyle(child.node, onLinkClick, ctx);
      if (styleInfo.usesDark) usesDark = true;
      const pushStmt = emitPushStr(child.node.children, "Span");
      if (styleInfo.highlightExpr || styleInfo.clickMsgExpr) {
        pieceStmts.push(`{ let __s = __draki_txt.len(); ${pushStmt} let __e = __draki_txt.len(); if __e > __s {`);
        if (styleInfo.highlightExpr) {
          highlightCount++;
          pieceStmts.push(`__draki_hl.push((__s..__e, ${styleInfo.highlightExpr}));`);
        }
        if (styleInfo.clickMsgExpr) {
          linkCount++;
          pieceStmts.push(`__draki_links.push(__s..__e);`);
          pieceStmts.push(`__draki_msgs.push(${styleInfo.clickMsgExpr});`);
        }
        pieceStmts.push("} }");
      } else if (pushStmt) {
        pieceStmts.push(pushStmt);
      }
    }

    const hasHighlights = highlightCount > 0;
    const hasLinks = linkCount > 0;
    // Pre-size: exact static bytes plus a small per-binding allowance for dynamic segments.
    const capacity = staticBytes + dynamicSegments * RICH_TEXT_DYNAMIC_SEGMENT_BYTES;
    if (usesDark && !ctx.darkVarInScope) stmts.push("let __draki_dark = theme_mode.is_dark();");
    if (usesFmtWrite) stmts.push("use std::fmt::Write as _;");
    stmts.push(`let mut __draki_txt = String::with_capacity(${capacity}usize);`);
    if (hasHighlights) {
      stmts.push(
        `let mut __draki_hl: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> = Vec::with_capacity(${highlightCount}usize);`,
      );
    }
    if (hasLinks) {
      stmts.push(
        `let mut __draki_links: Vec<std::ops::Range<usize>> = Vec::with_capacity(${linkCount}usize);`,
      );
      stmts.push(`let mut __draki_msgs: Vec<AppMessage> = Vec::with_capacity(${linkCount}usize);`);
    }
    stmts.push(...pieceStmts);

    const styledExpr = hasHighlights
      ? "gpui::StyledText::new(__draki_txt).with_highlights(__draki_hl)"
      : "gpui::StyledText::new(__draki_txt)";

    if (hasLinks) {
      const idExpr = allocElementIdExpr("rtext", undefined, ctx);
      stmts.push("let __draki_app = cx.entity();");
      stmts.push(
        `gpui::InteractiveText::new(${idExpr}, ${styledExpr}).on_click(__draki_links, move |__draki_idx, window, cx| { if let Some(__draki_msg) = __draki_msgs.get(__draki_idx).cloned() { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg, window, cx)); } })`,
      );
    } else {
      stmts.push(styledExpr);
    }
    textElementExpr = `{ ${stmts.join(" ")} }`;
  }

  const base = `gpui::div().child(${textElementExpr})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "text", hoverable: true })}.into_any_element()`;
}
