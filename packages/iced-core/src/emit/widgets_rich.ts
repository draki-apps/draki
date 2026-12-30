import { StaticEvalError, type IrNode } from "@draki/core";
import type { EmitViewContext, NodeEmitter } from "./context.ts";
import {
  emitAsStrExpr,
  emitFloatValueExpr,
  emitPayloadMessageClosure,
  emitStringRefExpr,
  emitUnitMessageExpr,
} from "./messages.ts";
import {
  assertIdent,
  emitFontStruct,
  emitLength,
  emitPadding,
  emitStateValueExpr,
  escapeRustString,
  formatFloat,
  formatIntOrFloat,
  isScopedLocalState,
  readBool,
  readLength,
  readNumber,
  readPadding,
  readString,
  statePathExpr,
} from "./primitives.ts";
import {
  appendCollectionChildren,
  emitSingleOrColumnChildren,
} from "./widgets_basic.ts";
import { emitImage, emitMotion, emitSvg } from "./widgets_media.ts";
import { emitSliderStyle } from "./widgets_style.ts";

export { emitImage, emitMotion, emitSvg };

export function emitTooltip(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const target = emitSingleOrColumnChildren(node.children, "Tooltip", ctx, emitNode);
  const contentProp = node.props.content;
  if (!contentProp) throw new StaticEvalError(`<Tooltip> requires a "content" prop.`);
  const tipExpr =
    contentProp.kind === "node"
      ? emitNode(contentProp.node, ctx)
      : `iced::widget::container(iced::widget::text(${emitStringRefExpr(contentProp, ctx)})).padding(8).style(iced::widget::container::rounded_box)`;

  const posMap: Record<string, string> = {
    top: "Top",
    bottom: "Bottom",
    left: "Left",
    right: "Right",
    follow: "FollowCursor",
  };
  const posVariant = posMap[readString(node.props, "position", "Tooltip") ?? "top"] ?? "Top";
  let expr = `iced::widget::tooltip(${target}, ${tipExpr}, iced::widget::tooltip::Position::${posVariant})`;

  const gap = readNumber(node.props, "gap", "Tooltip");
  if (gap !== undefined) expr += `.gap(${formatFloat(gap)})`;
  const padding = readPadding(node.props, "padding", "Tooltip");
  if (padding) expr += `.padding(${formatFloat(padding.top)})`;
  const delay = readNumber(node.props, "delay", "Tooltip");
  if (delay !== undefined) expr += `.delay(iced::time::Duration::from_millis(${Math.round(delay)}))`;
  const snap = readBool(node.props, "snap", "Tooltip");
  if (snap !== undefined) expr += `.snap_within_viewport(${snap})`;
  return expr;
}

export function emitMarkdown(node: IrNode, ctx: EmitViewContext): string {
  const size = readNumber(node.props, "size", "Markdown");
  const themeExpr = "to_iced_theme(theme_mode.mode)";
  const settingsExpr =
    size !== undefined
      ? `iced::widget::markdown::Settings::with_text_size(${formatFloat(size)}, ${themeExpr})`
      : themeExpr;
  const onLinkClick = node.props.on_link_click;
  const mapExpr = onLinkClick
    ? emitPayloadMessageClosure(onLinkClick, "Markdown", "onLinkClick", ctx)
    : ctx.mode.kind === "routed_page"
      ? "|_| RouteEvent::Noop"
      : "|_| AppMessage::Noop";

  const itemsProp = node.props.items;
  if (itemsProp && itemsProp.kind === "state") {
    const itemsRef = `&${statePathExpr(itemsProp.path, ctx, itemsProp.source)}`;
    return `iced::widget::markdown::view(${itemsRef}, ${settingsExpr}).map(${mapExpr})`;
  }

  const sourceProp = node.props.source ?? node.props.content;
  if (!sourceProp) {
    throw new StaticEvalError(
      `<Markdown> requires an "items" prop bound to a Vec<iced::widget::markdown::Item> state field, or a "source"/"content" markdown string/binding.`,
    );
  }

  const srcExpr = emitAsStrExpr(sourceProp, ctx, `""`, true);
  const resolvedSettings =
    size !== undefined
      ? settingsExpr
      : `iced::widget::markdown::Settings::from(${themeExpr})`;
  return [
    "{",
    "fn __draki_md_items<'a>(items: Vec<iced::widget::markdown::Item>, settings: iced::widget::markdown::Settings) -> iced::Element<'a, iced::widget::markdown::Uri> {",
    "let blocks = items.into_iter().enumerate().map(|(i, item)| match item {",
    "iced::widget::markdown::Item::Heading(level, text) => {",
    "let sz = match level { iced::widget::markdown::HeadingLevel::H1 => settings.h1_size, iced::widget::markdown::HeadingLevel::H2 => settings.h2_size, iced::widget::markdown::HeadingLevel::H3 => settings.h3_size, iced::widget::markdown::HeadingLevel::H4 => settings.h4_size, iced::widget::markdown::HeadingLevel::H5 => settings.h5_size, iced::widget::markdown::HeadingLevel::H6 => settings.h6_size };",
    "iced::widget::container(iced::widget::rich_text(text.spans(settings.style)).on_link_click(std::convert::identity).size(sz)).padding(iced::Padding { top: if i > 0 { settings.text_size.0 / 2.0 } else { 0.0 }, right: 0.0, bottom: 0.0, left: 0.0 }).into()",
    "}",
    "iced::widget::markdown::Item::Paragraph(text) => iced::widget::rich_text(text.spans(settings.style)).size(settings.text_size).on_link_click(std::convert::identity).into(),",
    "iced::widget::markdown::Item::CodeBlock { lines, .. } => {",
    "let body = iced::widget::Column::with_children(lines.into_iter().map(|line| iced::widget::rich_text(line.spans(settings.style)).font(settings.style.code_block_font).size(settings.code_size).on_link_click(std::convert::identity).into()).collect::<Vec<iced::Element<'a, iced::widget::markdown::Uri>>>());",
    "iced::widget::container(body).padding(settings.code_size.0 / 2.0).width(iced::Length::Fill).style(iced::widget::container::rounded_box).into()",
    "}",
    "iced::widget::markdown::Item::List { start, bullets } => iced::widget::Column::with_children(bullets.into_iter().enumerate().map(|(bi, bullet)| {",
    "let (prefix, sub_items) = match bullet { iced::widget::markdown::Bullet::Point { items } => (match start { Some(n) => format!(\"{}.\", n + bi as u64), None => \"•\".to_string() }, items), iced::widget::markdown::Bullet::Task { items, done } => (if done { \"[x]\".to_string() } else { \"[ ]\".to_string() }, items) };",
    "iced::widget::Row::new().spacing(settings.spacing.0).push(iced::widget::text(prefix).size(settings.text_size)).push(__draki_md_items(sub_items, settings)).into()",
    "}).collect::<Vec<iced::Element<'a, iced::widget::markdown::Uri>>>()).spacing(settings.spacing.0).into(),",
    "iced::widget::markdown::Item::Quote(sub_items) => iced::widget::container(__draki_md_items(sub_items, settings)).padding(iced::Padding { top: 0.0, right: 0.0, bottom: 0.0, left: settings.spacing.0 }).into(),",
    "iced::widget::markdown::Item::Rule => iced::widget::rule::horizontal(1).into(),",
    "iced::widget::markdown::Item::Image { title, alt, .. } => if !title.is_empty() { iced::widget::text(title).size(settings.text_size).into() } else { iced::widget::rich_text(alt.spans(settings.style)).size(settings.text_size).on_link_click(std::convert::identity).into() },",
    "iced::widget::markdown::Item::Table { columns, rows } => { let _ = rows; iced::widget::Row::with_children(columns.into_iter().map(|c| __draki_md_items(c.header, settings)).collect::<Vec<_>>()).spacing(settings.spacing.0).into() }",
    "});",
    "iced::widget::Column::with_children(blocks.collect::<Vec<iced::Element<'a, iced::widget::markdown::Uri>>>()).spacing(settings.spacing.0).into()",
    "}",
    `let __draki_md_parsed: Vec<iced::widget::markdown::Item> = iced::widget::markdown::parse(${srcExpr}).collect();`,
    `__draki_md_items(__draki_md_parsed, ${resolvedSettings}).map(${mapExpr})`,
    "}",
  ].join(" ");
}

export function emitStackOverlay(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let expr = `iced::widget::Stack::new()${appendCollectionChildren(node.children, "Stack", ctx, emitNode)}`;
  const width = readLength(node.props, "width", "Stack");
  if (width) expr += `.width(${emitLength(width)})`;
  const height = readLength(node.props, "height", "Stack");
  if (height) expr += `.height(${emitLength(height)})`;
  const clip = readBool(node.props, "clip", "Stack");
  if (clip !== undefined) expr += `.clip(${clip})`;
  return expr;
}

export function emitGrid(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let expr = `iced::widget::Grid::new()${appendCollectionChildren(node.children, "Grid", ctx, emitNode)}`;
  const columns = readNumber(node.props, "columns", "Grid");
  if (columns !== undefined) expr += `.columns(${columns})`;
  const fluid = readNumber(node.props, "fluid", "Grid");
  if (fluid !== undefined) expr += `.fluid(${formatFloat(fluid)})`;
  const spacing = readNumber(node.props, "spacing", "Grid");
  if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;
  const width = readLength(node.props, "width", "Grid");
  if (width && width.mode === "fixed") expr += `.width(${formatFloat(width.value)})`;
  const height = readLength(node.props, "height", "Grid");
  if (height) expr += `.height(${emitLength(height)})`;
  return expr;
}

export function emitPin(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let expr = `iced::widget::pin(${emitSingleOrColumnChildren(node.children, "Pin", ctx, emitNode)})`;
  const x = readNumber(node.props, "x", "Pin");
  if (x !== undefined) expr += `.x(${formatFloat(x)})`;
  const y = readNumber(node.props, "y", "Pin");
  if (y !== undefined) expr += `.y(${formatFloat(y)})`;
  const width = readLength(node.props, "width", "Pin");
  if (width) expr += `.width(${emitLength(width)})`;
  const height = readLength(node.props, "height", "Pin");
  if (height) expr += `.height(${emitLength(height)})`;
  return expr;
}

export function emitVerticalSlider(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "VerticalSlider") ?? 0;
  const max = readNumber(node.props, "max", "VerticalSlider") ?? 100;
  const valueExpr = emitFloatValueExpr(node.props.value, ctx, formatFloat(min));
  const onChange = node.props.on_change;
  if (!onChange) {
    throw new StaticEvalError(`<VerticalSlider> requires an "onChange" message handler.`);
  }
  const handler = emitPayloadMessageClosure(onChange, "VerticalSlider", "onChange", ctx);
  let expr = `iced::widget::vertical_slider(${formatFloat(min)}..=${formatFloat(max)}, ${valueExpr}, ${handler})`;
  const step = readNumber(node.props, "step", "VerticalSlider");
  if (step !== undefined) expr += `.step(${formatFloat(step)})`;
  const width = readLength(node.props, "width", "VerticalSlider");
  if (width && width.mode === "fixed") expr += `.width(${formatFloat(width.value)})`;
  const height = readLength(node.props, "height", "VerticalSlider");
  if (height) expr += `.height(${emitLength(height)})`;
  expr += emitSliderStyle(node);
  return expr;
}

export function emitMouseArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let expr = `iced::widget::mouse_area(${emitSingleOrColumnChildren(node.children, "MouseArea", ctx, emitNode)})`;
  const handlers: Array<[string, string]> = [
    ["on_press", "on_press"],
    ["on_release", "on_release"],
    ["on_double_click", "on_double_click"],
    ["on_right_press", "on_right_press"],
    ["on_middle_press", "on_middle_press"],
    ["on_enter", "on_enter"],
    ["on_exit", "on_exit"],
  ];
  for (const [propKey, method] of handlers) {
    const val = node.props[propKey];
    if (val) expr += `.${method}(${emitUnitMessageExpr(val, "MouseArea", propKey, ctx)})`;
  }
  const cursor = readString(node.props, "cursor", "MouseArea");
  if (cursor) {
    const cursorMap: Record<string, string> = {
      idle: "Idle",
      pointer: "Pointer",
      grab: "Grab",
      grabbing: "Grabbing",
      text: "Text",
      crosshair: "Crosshair",
      "not-allowed": "NotAllowed",
      "zoom-in": "ZoomIn",
      "zoom-out": "ZoomOut",
    };
    expr += `.interaction(iced::mouse::Interaction::${cursorMap[cursor] ?? "Idle"})`;
  }
  return expr;
}

export function emitQrCode(node: IrNode, ctx: EmitViewContext): string {
  const dataProp = node.props.data;
  if (!dataProp || dataProp.kind !== "state") {
    throw new StaticEvalError(
      `<QrCode> requires a "data" prop bound to an iced::widget::qr_code::Data state field.`,
    );
  }
  let expr = `iced::widget::qr_code(&${statePathExpr(dataProp.path, ctx, dataProp.source)})`;
  const cellSize = readNumber(node.props, "cell_size", "QrCode");
  if (cellSize !== undefined) expr += `.cell_size(${formatFloat(cellSize)})`;
  const totalSize = readNumber(node.props, "total_size", "QrCode");
  if (totalSize !== undefined) expr += `.total_size(${formatFloat(totalSize)})`;
  return expr;
}

function emitHighlightThemeExpr(val: IrNode["props"][string] | undefined, ctx: EmitViewContext): string {
  const mapStatic = (name: string): string => {
    switch (name.toLowerCase()) {
      case "solarized-dark":
      case "solarizeddark":
        return "iced::highlighter::Theme::SolarizedDark";
      case "base16-eighties":
      case "base16eighties":
        return "iced::highlighter::Theme::Base16Eighties";
      case "base16-mocha":
      case "base16mocha":
        return "iced::highlighter::Theme::Base16Mocha";
      case "inspired-github":
      case "inspiredgithub":
        return "iced::highlighter::Theme::InspiredGitHub";
      default:
        return "iced::highlighter::Theme::Base16Ocean";
    }
  };
  if (!val) return "iced::highlighter::Theme::Base16Ocean";
  if (val.kind === "string") return mapStatic(val.value);
  if (val.kind === "state") {
    const matchTarget = isScopedLocalState(val.path, ctx, val.source, val.index_var)
      ? emitStateValueExpr(val.path, ctx, val.source, val.index_var)
      : `${statePathExpr(val.path, ctx, val.source)}.as_str()`;
    return `match ${matchTarget} { "solarized-dark" => iced::highlighter::Theme::SolarizedDark, "base16-eighties" => iced::highlighter::Theme::Base16Eighties, "base16-mocha" => iced::highlighter::Theme::Base16Mocha, "inspired-github" => iced::highlighter::Theme::InspiredGitHub, _ => iced::highlighter::Theme::Base16Ocean }`;
  }
  return "iced::highlighter::Theme::Base16Ocean";
}

export function emitTextEditor(node: IrNode, ctx: EmitViewContext): string {
  const contentProp = node.props.content;
  if (!contentProp || contentProp.kind !== "state") {
    throw new StaticEvalError(
      `<TextEditor> requires a "content" prop bound to an iced::widget::text_editor::Content state field.`,
    );
  }
  let expr = `iced::widget::text_editor(&${statePathExpr(contentProp.path, ctx, contentProp.source)})`;
  if (node.props.placeholder) {
    expr += `.placeholder(${emitStringRefExpr(node.props.placeholder, ctx)})`;
  }
  if (node.props.on_action) {
    expr += `.on_action(${emitPayloadMessageClosure(node.props.on_action, "TextEditor", "onAction", ctx)})`;
  }
  if (ctx.hasAnyShortcuts) {
    // Iced 0.14 `TextEditor` handles `Binding::Unfocus` (Escape) without calling
    // `shell.capture_event()`, leaving `status == Ignored` while already clearing focus.
    // Wrapping `Binding::Unfocus` in `Binding::Sequence(vec![Binding::Unfocus])` triggers
    // `shell.capture_event()` so `allowInInput: false` Escape shortcuts do not fire on the
    // unfocus keypress, while a second Escape after unfocus fires normally.
    expr += `.key_binding(|key_press| match iced::widget::text_editor::Binding::from_key_press(key_press) { Some(iced::widget::text_editor::Binding::Unfocus) => Some(iced::widget::text_editor::Binding::Sequence(vec![iced::widget::text_editor::Binding::Unfocus])), other => other })`;
  }
  if (node.props.highlight) {
    const syntaxExpr = emitStringRefExpr(node.props.highlight, ctx, `"md"`);
    const themeExpr = emitHighlightThemeExpr(node.props.highlight_theme, ctx);
    expr += `.highlight(${syntaxExpr}, ${themeExpr})`;
  }
  const height = readLength(node.props, "height", "TextEditor");
  if (height) expr += `.height(${emitLength(height)})`;
  const padding = readPadding(node.props, "padding", "TextEditor");
  if (padding) expr += `.padding(${emitPadding(padding)})`;
  const size = readNumber(node.props, "size", "TextEditor");
  if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;
  const fontExpr = emitFontStruct(node.props, "TextEditor");
  if (fontExpr) expr += `.font(${fontExpr})`;
  return expr;
}

function wrapClosureOutput(rawClosure: string, ctor: string): string {
  if (rawClosure.startsWith("move |v| ")) {
    return `move |v| ${ctor}(${rawClosure.slice(9)})`;
  }
  if (rawClosure.startsWith("|v| ")) {
    return `|v| ${ctor}(${rawClosure.slice(4)})`;
  }
  if (rawClosure.startsWith("move |_| ")) {
    return `move |_| ${ctor}(${rawClosure.slice(9)})`;
  }
  if (rawClosure.startsWith("|_| ")) {
    return `|_| ${ctor}(${rawClosure.slice(4)})`;
  }
  return `move |v| ${ctor}((${rawClosure})(v))`;
}

export function emitComboBox(node: IrNode, ctx: EmitViewContext): string {
  const stateProp = node.props.state;
  if (!stateProp || stateProp.kind !== "state") {
    throw new StaticEvalError(
      `<ComboBox> requires a "state" prop bound to an iced::widget::combo_box::State<String> field.`,
    );
  }
  const handlerProp = node.props.on_select ?? node.props.on_change;
  if (!handlerProp) {
    throw new StaticEvalError(`<ComboBox> requires an "onSelect" (or "onChange") handler.`);
  }
  const stateRef = `&${statePathExpr(stateProp.path, ctx, stateProp.source)}`;
  const placeholder = emitStringRefExpr(node.props.placeholder, ctx, `""`);
  let selectionExpr = "None";
  if (node.props.value?.kind === "state") {
    if (
      isScopedLocalState(
        node.props.value.path,
        ctx,
        node.props.value.source,
        node.props.value.index_var,
      )
    ) {
      const base = statePathExpr(node.props.value.path, ctx, node.props.value.source);
      const idx = assertIdent(node.props.value.index_var!, "loop index");
      selectionExpr = `${base}.get(&${idx}).filter(|s| !s.is_empty())`;
    } else {
      const valExpr = statePathExpr(node.props.value.path, ctx, node.props.value.source);
      selectionExpr = `(!${valExpr}.is_empty()).then_some(&${valExpr})`;
    }
  }
  const rawOnSelected = emitPayloadMessageClosure(handlerProp, "ComboBox", "onSelect", ctx);
  const onSelected = ctx.trackComboBoxFocus
    ? wrapClosureOutput(rawOnSelected, "__DrakiComboBoxMsg::Selected")
    : rawOnSelected;
  let expr = `iced::widget::combo_box(${stateRef}, ${placeholder}, ${selectionExpr}, ${onSelected})`;
  if (node.props.on_query_change) {
    const rawOnInput = emitPayloadMessageClosure(
      node.props.on_query_change,
      "ComboBox",
      "onQueryChange",
      ctx,
    );
    expr += `.on_input(${
      ctx.trackComboBoxFocus ? wrapClosureOutput(rawOnInput, "__DrakiComboBoxMsg::Inner") : rawOnInput
    })`;
  }
  if (ctx.trackComboBoxFocus) {
    if (node.props.on_open) {
      expr += `.on_open(__DrakiComboBoxMsg::Opened(Some(${emitUnitMessageExpr(node.props.on_open, "ComboBox", "onOpen", ctx)})))`;
    } else {
      expr += ".on_open(__DrakiComboBoxMsg::Opened(None))";
    }
    if (node.props.on_close) {
      expr += `.on_close(__DrakiComboBoxMsg::Closed(Some(${emitUnitMessageExpr(node.props.on_close, "ComboBox", "onClose", ctx)})))`;
    } else {
      expr += ".on_close(__DrakiComboBoxMsg::Closed(None))";
    }
  } else {
    if (node.props.on_open) {
      expr += `.on_open(${emitUnitMessageExpr(node.props.on_open, "ComboBox", "onOpen", ctx)})`;
    }
    if (node.props.on_close) {
      expr += `.on_close(${emitUnitMessageExpr(node.props.on_close, "ComboBox", "onClose", ctx)})`;
    }
  }
  const width = readLength(node.props, "width", "ComboBox");
  if (width) expr += `.width(${emitLength(width)})`;
  const padding = readPadding(node.props, "padding", "ComboBox");
  if (padding) expr += `.padding(${emitPadding(padding)})`;
  if (ctx.trackComboBoxFocus) {
    return `__DrakiComboBoxFocus::new(${expr})`;
  }
  return expr;
}
