import type { EngineEmitHelpers, IrNode, IrValue } from "@draki/core";
import { DND_BOX_STYLE_PROPS } from "./box_props.ts";
import { formatRustFloat } from "./emit_shared.ts";

const BOX_PROP_KEYS = DND_BOX_STYLE_PROPS;

function hasBoxStyle(node: IrNode): boolean {
  return BOX_PROP_KEYS.some((key) => node.props[key] !== undefined) || Boolean(node.debug?.className);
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
  engine: "iced" | "gpui",
  helpers: EngineEmitHelpers,
): string {
  if (!hasBoxStyle(node)) return expr;
  if (engine === "gpui") return wrapGpui(expr, node, helpers);
  return wrapIced(expr, node, helpers);
}


function wrapGpui(expr: string, node: IrNode, helpers: EngineEmitHelpers): string {
  let styled = "gpui::div().flex().flex_col()";
  const wProp = node.props.width;
  if (wProp?.kind === "length" && wProp.mode === "shrink") {
    styled += ".w_auto()";
  } else {
    const width = helpers.emitLength(wProp);
    if (width) styled += `.w(${width})`;
    else if (wProp?.kind === "length" && wProp.mode === "fill") styled += ".w_full()";
  }
  const hProp = node.props.height;
  if (hProp?.kind === "length" && hProp.mode === "shrink") {
    styled += ".h_auto()";
  } else {
    const height = helpers.emitLength(hProp);
    if (height) styled += `.h(${height})`;
    else if (hProp?.kind === "length" && hProp.mode === "fill") styled += ".h_full()";
  }
  if (node.props.min_width?.kind === "number") {
    styled +=
      node.props.min_width.value === 0
        ? ".min_w_0()"
        : `.min_w(gpui::px(${formatRustFloat(node.props.min_width.value)}))`;
  }
  if (node.props.min_height?.kind === "number") {
    styled +=
      node.props.min_height.value === 0
        ? ".min_h_0()"
        : `.min_h(gpui::px(${formatRustFloat(node.props.min_height.value)}))`;
  }
  if (node.props.max_width?.kind === "number") {
    styled += `.max_w(gpui::px(${formatRustFloat(node.props.max_width.value)}))`;
  }
  if (node.props.max_height?.kind === "number") {
    styled += `.max_h(gpui::px(${formatRustFloat(node.props.max_height.value)}))`;
  }
  let handledShrink = false;
  if (node.props.flex?.kind === "number") {
    const flexVal = node.props.flex.value;
    if (flexVal === 1) {
      styled += ".flex_1()";
    } else if (
      flexVal === 0 &&
      node.props.flex_shrink?.kind === "number" &&
      node.props.flex_shrink.value === 0
    ) {
      styled += ".flex_none()";
      handledShrink = true;
    } else if (flexVal === 0) {
      styled += ".map(|mut __s| { __s.style().flex_grow = Some(0.0_f32); __s })";
    } else {
      styled += `.map(|mut __s| { __s.style().flex_grow = Some(${formatRustFloat(flexVal)}); __s }).flex_basis(gpui::px(0.0_f32))`;
    }
  }
  if (!handledShrink && node.props.flex_shrink?.kind === "number") {
    const shrinkVal = node.props.flex_shrink.value;
    if (shrinkVal === 0) {
      styled += ".flex_shrink_0()";
    } else if (shrinkVal === 1) {
      styled += ".flex_shrink()";
    } else {
      styled += `.map(|mut __s| { __s.style().flex_shrink = Some(${formatRustFloat(shrinkVal)}); __s })`;
    }
  }
  if (node.props.padding?.kind === "padding") {
    const p = node.props.padding;
    if (p.top > 0) styled += `.pt(gpui::px(${formatRustFloat(p.top)}))`;
    if (p.right > 0) styled += `.pr(gpui::px(${formatRustFloat(p.right)}))`;
    if (p.bottom > 0) styled += `.pb(gpui::px(${formatRustFloat(p.bottom)}))`;
    if (p.left > 0) styled += `.pl(gpui::px(${formatRustFloat(p.left)}))`;
  }
  if (node.props.color?.kind === "color") styled += `.text_color(${gpuiColor(node.props.color)})`;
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
  let width = icedLength(node.props.width);
  if (!width && node.props.flex?.kind === "number") {
    if (node.props.flex.value > 0) {
      const portion = Math.max(1, Math.min(65535, Math.round(node.props.flex.value)));
      width = portion === 1 ? "iced::Length::Fill" : `iced::Length::FillPortion(${portion})`;
    } else if (node.props.flex.value === 0) {
      width = "iced::Length::Shrink";
    }
  } else if (
    !width &&
    node.props.flex_shrink?.kind === "number" &&
    node.props.flex_shrink.value === 0
  ) {
    width = "iced::Length::Shrink";
  }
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
  const minW = node.props.min_width?.kind === "number" ? Math.max(0, node.props.min_width.value) : 0;
  const minH = node.props.min_height?.kind === "number" ? Math.max(0, node.props.min_height.value) : 0;
  if (minW > 0 || minH > 0) {
    wrapped = `draki_plugin_dnd::iced::min_size(${wrapped}, ${formatRustFloat(minW)}, ${formatRustFloat(minH)})`;
  }
  return wrapped;
}
