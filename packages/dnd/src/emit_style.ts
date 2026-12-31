import type { EngineEmitHelpers, IrNode, IrValue } from "@draki/core";
import { DND_BOX_STYLE_PROPS } from "./box_props.ts";
import { escapeRustString, formatRustFloat } from "./emit_shared.ts";

const BOX_PROP_KEYS = DND_BOX_STYLE_PROPS;

function hasBoxStyle(node: IrNode): boolean {
  return BOX_PROP_KEYS.some((key) => node.props[key] !== undefined) || Boolean(node.debug?.className);
}

function colorCss(c: Extract<IrValue, { kind: "color" }>): string {
  const r = Math.max(0, Math.min(255, Math.round(c.r)));
  const g = Math.max(0, Math.min(255, Math.round(c.g)));
  const b = Math.max(0, Math.min(255, Math.round(c.b)));
  if (c.a !== undefined && c.a < 0.999) {
    return `draki_web_core::WebColor::rgba(${r}, ${g}, ${b}, ${formatRustFloat(c.a)})`;
  }
  return `draki_web_core::WebColor::rgb(${r}, ${g}, ${b})`;
}

function icedColor(c: Extract<IrValue, { kind: "color" }>): string {
  if (c.a === 0) return "iced::Color::TRANSPARENT";
  if (c.a !== undefined && c.a < 1) {
    return `iced::Color::from_rgba8(${Math.round(c.r)}, ${Math.round(c.g)}, ${Math.round(c.b)}, ${formatRustFloat(c.a)})`;
  }
  return `iced::Color::from_rgb8(${Math.round(c.r)}, ${Math.round(c.g)}, ${Math.round(c.b)})`;
}

function gpuiColor(c: Extract<IrValue, { kind: "color" }>): string {
  if (c.a === 0) return "gpui::transparent_black()";
  if (c.a !== undefined && c.a < 1) {
    return `draki_gpui_core::rgba_f32(${Math.round(c.r)}, ${Math.round(c.g)}, ${Math.round(c.b)}, ${formatRustFloat(c.a)})`;
  }
  return `draki_gpui_core::rgb_u8(${Math.round(c.r)}, ${Math.round(c.g)}, ${Math.round(c.b)})`;
}

function radiusCss(radius: IrValue): string | undefined {
  if (radius.kind === "number") return `.radius(${formatRustFloat(radius.value)})`;
  if (radius.kind !== "radius") return undefined;
  const r = radius;
  if (
    r.top_left === r.top_right &&
    r.top_right === r.bottom_right &&
    r.bottom_right === r.bottom_left
  ) {
    return `.radius(${formatRustFloat(r.top_left)})`;
  }
  const css = `${r.top_left}px ${r.top_right}px ${r.bottom_right}px ${r.bottom_left}px`;
  return `.custom_prop("border-radius", ${escapeRustString(css)})`;
}

function icedLength(val: IrValue | undefined): string | undefined {
  if (!val || val.kind !== "length") return undefined;
  if (val.mode === "fill") return "iced::Length::Fill";
  if (val.mode === "shrink") return "iced::Length::Shrink";
  if (val.mode === "fixed") return `iced::Length::Fixed(${formatRustFloat(val.value)})`;
  return undefined;
}

export function wrapDndStyle(
  expr: string,
  node: IrNode,
  engine: "iced" | "gpui" | "web",
  helpers: EngineEmitHelpers,
): string {
  if (!hasBoxStyle(node)) return expr;
  if (engine === "web") return wrapWeb(expr, node);
  if (engine === "gpui") return wrapGpui(expr, node, helpers);
  return wrapIced(expr, node, helpers);
}

function wrapWeb(expr: string, node: IrNode): string {
  let style = "draki_web_core::WebStyle::new()";
  const width = node.props.width;
  if (width?.kind === "length") {
    if (width.mode === "fill") style += ".width(draki_web_core::WebLength::Fill)";
    else if (width.mode === "shrink") style += ".width(draki_web_core::WebLength::Shrink)";
    else if (width.mode === "fixed") style += `.width(draki_web_core::WebLength::Px(${formatRustFloat(width.value)}))`;
  }
  const height = node.props.height;
  if (height?.kind === "length") {
    if (height.mode === "fill") style += ".height(draki_web_core::WebLength::Fill)";
    else if (height.mode === "shrink") style += ".height(draki_web_core::WebLength::Shrink)";
    else if (height.mode === "fixed") style += `.height(draki_web_core::WebLength::Px(${formatRustFloat(height.value)}))`;
  }
  if (node.props.max_width?.kind === "number") {
    style += `.max_width(draki_web_core::WebLength::Px(${formatRustFloat(node.props.max_width.value)}))`;
  }
  if (node.props.max_height?.kind === "number") {
    style += `.max_height(draki_web_core::WebLength::Px(${formatRustFloat(node.props.max_height.value)}))`;
  }
  if (node.props.padding?.kind === "padding") {
    const p = node.props.padding;
    style += `.padding(draki_web_core::WebSpacing::trbl(${formatRustFloat(p.top)}, ${formatRustFloat(p.right)}, ${formatRustFloat(p.bottom)}, ${formatRustFloat(p.left)}))`;
  }
  if (node.props.bg?.kind === "color") style += `.bg(${colorCss(node.props.bg)})`;
  if (node.props.color?.kind === "color") style += `.text_color(${colorCss(node.props.color)})`;
  const radius = node.props.radius ? radiusCss(node.props.radius) : undefined;
  if (radius) style += radius;
  if (node.props.border_width?.kind === "number" || node.props.border_color?.kind === "color") {
    const bw = node.props.border_width?.kind === "number" ? node.props.border_width.value : 1;
    const bc =
      node.props.border_color?.kind === "color"
        ? colorCss(node.props.border_color)
        : "draki_web_core::WebColor::rgba(0, 0, 0, 0.12_f32)";
    style += `.border(${formatRustFloat(bw)}, ${bc})`;
  }
  let wrapped = `draki_web_core::container(${expr})`;
  if (node.debug?.className) wrapped += `.class(${escapeRustString(node.debug.className)})`;
  if (style !== "draki_web_core::WebStyle::new()") wrapped += `.style(${style})`;
  return wrapped;
}

function wrapGpui(expr: string, node: IrNode, helpers: EngineEmitHelpers): string {
  let styled = "gpui::div().flex().flex_col()";
  const width = helpers.emitLength(node.props.width);
  if (width) styled += `.w(${width})`;
  else if (node.props.width?.kind === "length" && node.props.width.mode === "fill") styled += ".w_full()";
  const height = helpers.emitLength(node.props.height);
  if (height) styled += `.h(${height})`;
  else if (node.props.height?.kind === "length" && node.props.height.mode === "fill") styled += ".h_full()";
  if (node.props.max_width?.kind === "number") {
    styled += `.max_w(gpui::px(${formatRustFloat(node.props.max_width.value)}))`;
  }
  if (node.props.max_height?.kind === "number") {
    styled += `.max_h(gpui::px(${formatRustFloat(node.props.max_height.value)}))`;
  }
  if (node.props.padding?.kind === "padding") {
    const p = node.props.padding;
    if (p.top > 0) styled += `.pt(gpui::px(${formatRustFloat(p.top)}))`;
    if (p.right > 0) styled += `.pr(gpui::px(${formatRustFloat(p.right)}))`;
    if (p.bottom > 0) styled += `.pb(gpui::px(${formatRustFloat(p.bottom)}))`;
    if (p.left > 0) styled += `.pl(gpui::px(${formatRustFloat(p.left)}))`;
  }
  if (node.props.bg?.kind === "color") styled += `.bg(${gpuiColor(node.props.bg)})`;
  if (node.props.border_width?.kind === "number" && node.props.border_width.value > 0) {
    styled += `.border(gpui::px(${formatRustFloat(node.props.border_width.value)}))`;
  }
  if (node.props.border_color?.kind === "color") {
    styled += `.border_color(${gpuiColor(node.props.border_color)})`;
  }
  if (node.props.radius?.kind === "number") {
    styled += `.rounded(gpui::px(${formatRustFloat(node.props.radius.value)}))`;
  } else if (node.props.radius?.kind === "radius") {
    const r = node.props.radius;
    styled += `.rounded_tl(gpui::px(${formatRustFloat(r.top_left)})).rounded_tr(gpui::px(${formatRustFloat(r.top_right)})).rounded_br(gpui::px(${formatRustFloat(r.bottom_right)})).rounded_bl(gpui::px(${formatRustFloat(r.bottom_left)}))`;
  }
  return `${styled}.child(${expr}).into_any_element()`;
}

function wrapIced(expr: string, node: IrNode, _helpers: EngineEmitHelpers): string {
  let wrapped = `iced::widget::container(${expr})`;
  const width = icedLength(node.props.width);
  if (width) wrapped += `.width(${width})`;
  const height = icedLength(node.props.height);
  if (height) wrapped += `.height(${height})`;
  if (node.props.max_width?.kind === "number") {
    wrapped += `.max_width(${formatRustFloat(node.props.max_width.value)})`;
  }
  if (node.props.max_height?.kind === "number") {
    wrapped += `.max_height(${formatRustFloat(node.props.max_height.value)})`;
  }
  if (node.props.padding?.kind === "padding") {
    const p = node.props.padding;
    wrapped += `.padding(iced::Padding { top: ${formatRustFloat(p.top)}, right: ${formatRustFloat(p.right)}, bottom: ${formatRustFloat(p.bottom)}, left: ${formatRustFloat(p.left)} })`;
  }
  const fields: string[] = [];
  if (node.props.color?.kind === "color") fields.push(`text_color: Some(${icedColor(node.props.color)})`);
  if (node.props.bg?.kind === "color") {
    fields.push(`background: Some(iced::Background::Color(${icedColor(node.props.bg)}))`);
  }
  const borderFields: string[] = [];
  if (node.props.border_color?.kind === "color") borderFields.push(`color: ${icedColor(node.props.border_color)}`);
  if (node.props.border_width?.kind === "number") {
    borderFields.push(`width: ${formatRustFloat(node.props.border_width.value)}`);
  }
  if (node.props.radius?.kind === "number") {
    borderFields.push(`radius: ${formatRustFloat(node.props.radius.value)}.into()`);
  } else if (node.props.radius?.kind === "radius") {
    const r = node.props.radius;
    if (
      r.top_left === r.top_right &&
      r.top_right === r.bottom_right &&
      r.bottom_right === r.bottom_left
    ) {
      borderFields.push(`radius: ${formatRustFloat(r.top_left)}.into()`);
    } else {
      borderFields.push(
        `radius: iced::border::Radius { top_left: ${formatRustFloat(r.top_left)}, top_right: ${formatRustFloat(r.top_right)}, bottom_right: ${formatRustFloat(r.bottom_right)}, bottom_left: ${formatRustFloat(r.bottom_left)} }`,
      );
    }
  }
  if (borderFields.length > 0) {
    fields.push(`border: iced::Border { ${borderFields.join(", ")}, ..Default::default() }`);
  }
  if (fields.length > 0) {
    wrapped += `.style(|_theme| iced::widget::container::Style { ${fields.join(", ")}, ..Default::default() })`;
  }
  return wrapped;
}
