import { StaticEvalError, toSnakeCase, type IrNode } from "@draki/core";
import type { EmitViewContext, NodeEmitter } from "./context.ts";
import { emitDynamicFixedLength, emitDynamicPixels, wrapWithPreludeLets } from "./dynamic_style.ts";
import {
  emitIrBorrowedStrOpExpr,
  emitIrExpr,
  emitKeyRefExpr,
  emitStateReadExpr,
} from "./expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitPayloadClosureWithDisabled,
  emitPayloadMessageClosure,
  emitStringRefExpr,
  emitUnitMessageExpr,
} from "./messages.ts";
import {
  assertIdent,
  emitFontStruct,
  emitLength,
  emitPadding,
  escapeRustString,
  formatFloat,
  formatIntOrFloat,
  isScopedLocalStateInfo,
  readBool,
  readLength,
  readNumber,
  readPadding,
  readString,
  resolveCrossAxisLengths,
  statePathExpr,
  wrapIcedCrossAxisFraction,
  wrapIcedDisabledGuard,
} from "./primitives.ts";
import {
  appendCollectionChildren,
  emitSingleOrColumnChildren,
  maybeOutlineIcedNode,
} from "./widgets_basic.ts";
import { emitImage, emitMotion, emitSvg } from "./widgets_media.ts";
import { emitSliderStyle, emitTextEditorStyle } from "./widgets_style.ts";

export { emitImage, emitMotion, emitSvg };

export function emitTooltip(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const target = emitSingleOrColumnChildren(node.children, "Tooltip", { ...ctx, parentAxis: "column" }, emitNode);
  const contentProp = node.props.content;
  if (!contentProp) throw new StaticEvalError(`<Tooltip> requires a "content" prop.`);
  const tipExpr =
    contentProp.kind === "node"
      ? maybeOutlineIcedNode(contentProp.node, ctx, emitNode)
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

  const dyn = node.dynamic_styles;
  const gap = readNumber(node.props, "gap", "Tooltip");
  if (gap !== undefined) expr += `.gap(${formatFloat(gap)})`;
  const padding = readPadding(node.props, "padding", "Tooltip");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${formatFloat(padding.top)})`;
  const delay = readNumber(node.props, "delay", "Tooltip");
  if (delay !== undefined) {
    expr += `.delay(iced::time::Duration::from_millis(${Math.max(0, Math.round(delay))}))`;
  }
  const snap = readBool(node.props, "snap", "Tooltip");
  if (snap !== undefined) expr += `.snap_within_viewport(${snap})`;
  return expr;
}

function isPlaceOrLiteralMarkdownExpr(expr: import("@draki/core").IrExpr): boolean {
  return (
    expr.kind === "literal_string" ||
    expr.kind === "state" ||
    expr.kind === "param" ||
    expr.kind === "route_pathname" ||
    expr.kind === "route_hash" ||
    expr.kind === "route_query" ||
    expr.kind === "route_error_message" ||
    expr.kind === "theme_name"
  );
}

function emitMarkdownSourceBindings(
  sourceProp: NonNullable<IrNode["props"][string]>,
  ctx: EmitViewContext,
): string[] {
  if (sourceProp.kind !== "expr") {
    return [`let __draki_md_source: &str = ${emitAsStrExpr(sourceProp, ctx, `""`, true)};`];
  }
  const borrowed = emitIrBorrowedStrOpExpr(sourceProp.expr, ctx, false);
  if (borrowed !== undefined) {
    return [`let __draki_md_source: &str = ${borrowed};`];
  }
  if (isPlaceOrLiteralMarkdownExpr(sourceProp.expr)) {
    return [`let __draki_md_source: &str = ${emitAsStrExpr(sourceProp, ctx, `""`, true)};`];
  }
  return [
    `let __draki_md_owned = ${emitIrExpr(sourceProp.expr, ctx)};`,
    "let __draki_md_source: &str = AsRef::<str>::as_ref(&__draki_md_owned);",
  ];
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

  const resolvedSettings =
    size !== undefined
      ? settingsExpr
      : `iced::widget::markdown::Settings::from(${themeExpr})`;
  return [
    "{",
    ...emitMarkdownSourceBindings(sourceProp, ctx),
    `iced::widget::markdown::view(markdown_cache.get(__draki_md_source), ${resolvedSettings}).map(${mapExpr})`,
    "}",
  ].join("\n");
}

export function emitStackOverlay(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const childCtx: EmitViewContext = { ...ctx, parentAxis: "column" };
  let expr = `iced::widget::Stack::new()${appendCollectionChildren(node.children, "Stack", childCtx, emitNode)}`;
  const dyn = node.dynamic_styles;
  const { width, height, crossWidthRatio, crossHeightRatio } = resolveCrossAxisLengths(
    node.props,
    dyn,
    "Stack",
    ctx.parentAxis,
  );
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;
  const clip = readBool(node.props, "clip", "Stack");
  if (clip !== undefined) expr += `.clip(${clip})`;
  return wrapIcedCrossAxisFraction(expr, crossWidthRatio, crossHeightRatio);
}

export function emitGrid(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const childCtx: EmitViewContext = { ...ctx, parentAxis: "column" };
  let expr = `iced::widget::Grid::new()${appendCollectionChildren(node.children, "Grid", childCtx, emitNode)}`;
  const dyn = node.dynamic_styles;
  const columns = readNumber(node.props, "columns", "Grid");
  if (columns !== undefined) expr += `.columns(${Math.max(1, Math.trunc(columns))})`;
  const fluid = readNumber(node.props, "fluid", "Grid");
  if (fluid !== undefined) expr += `.fluid(${formatFloat(fluid)})`;
  const spacing = readNumber(node.props, "spacing", "Grid");
  if (dyn?.spacing) expr += `.spacing(${emitDynamicPixels(dyn.spacing, ctx)})`;
  else if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;
  const width = readLength(node.props, "width", "Grid", ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicPixels(dyn.width, ctx)})`;
  else if (width && width.mode === "fixed") expr += `.width(${formatFloat(width.value)})`;
  const height = readLength(node.props, "height", "Grid", ctx.parentAxis);
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;
  return expr;
}

export function emitPin(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const childCtx: EmitViewContext = { ...ctx, parentAxis: "column" };
  let expr = `iced::widget::pin(${emitSingleOrColumnChildren(node.children, "Pin", childCtx, emitNode)})`;
  const dyn = node.dynamic_styles;
  const x = readNumber(node.props, "x", "Pin");
  if (x !== undefined) expr += `.x(${formatFloat(x)})`;
  const y = readNumber(node.props, "y", "Pin");
  if (y !== undefined) expr += `.y(${formatFloat(y)})`;
  const { width, height, crossWidthRatio, crossHeightRatio } = resolveCrossAxisLengths(
    node.props,
    dyn,
    "Pin",
    ctx.parentAxis,
  );
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;
  return wrapIcedCrossAxisFraction(expr, crossWidthRatio, crossHeightRatio);
}

export function emitVerticalSlider(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "VerticalSlider") ?? 0;
  const max = readNumber(node.props, "max", "VerticalSlider") ?? 100;
  const valueExpr = emitFloatValueExpr(node.props.value, ctx, formatFloat(min));
  const onChange = node.props.on_change;
  if (!onChange) {
    throw new StaticEvalError(`<VerticalSlider> requires an "onChange" message handler.`);
  }
  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");
  const noopMsg = ctx.mode.kind === "routed_page" ? "RouteEvent::Noop" : "AppMessage::Noop";
  const handler = isStaticDisabled
    ? `|_| ${noopMsg}`
    : isDynamicDisabled
      ? emitPayloadClosureWithDisabled(onChange, "VerticalSlider", "onChange", ctx, {
          disabledVar: "__draki_disabled",
        })
      : emitPayloadMessageClosure(onChange, "VerticalSlider", "onChange", ctx);
  let expr = `iced::widget::vertical_slider(${formatFloat(min)}..=${formatFloat(max)}, ${valueExpr}, ${handler})`;
  const step = readNumber(node.props, "step", "VerticalSlider");
  if (step !== undefined) expr += `.step(${formatFloat(step)})`;
  const width = readLength(node.props, "width", "VerticalSlider", ctx.parentAxis);
  if (width && width.mode === "fixed") expr += `.width(${formatFloat(width.value)})`;
  const height = readLength(node.props, "height", "VerticalSlider", ctx.parentAxis);
  if (height) expr += `.height(${emitLength(height)})`;
  const sliderStyle = emitSliderStyle(node, ctx);
  expr += sliderStyle.suffix;
  const lets = [...sliderStyle.lets];
  if (isStaticDisabled) {
    expr = wrapIcedDisabledGuard(expr, "true");
  } else if (isDynamicDisabled && disabled) {
    lets.unshift(`let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")};`);
    expr = wrapIcedDisabledGuard(expr, "__draki_disabled");
  }
  return wrapWithPreludeLets(expr, lets);
}

export function emitMouseArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const childCtx: EmitViewContext = { ...ctx, parentAxis: "column" };
  let expr = `iced::widget::mouse_area(${emitSingleOrColumnChildren(node.children, "MouseArea", childCtx, emitNode)})`;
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
      `<QrCode> requires a "data" prop bound to an Option<iced::widget::qr_code::Data> state field.`,
    );
  }
  const dataExpr = statePathExpr(dataProp.path, ctx, dataProp.source);
  let qrExpr = "iced::widget::qr_code(__qr)";
  const cellSize = readNumber(node.props, "cell_size", "QrCode");
  if (cellSize !== undefined) qrExpr += `.cell_size(${formatFloat(cellSize)})`;
  const totalSize = readNumber(node.props, "total_size", "QrCode");
  if (totalSize !== undefined) qrExpr += `.total_size(${formatFloat(totalSize)})`;
  return `match ${dataExpr}.as_ref() { Some(__qr) => iced::Element::from(${qrExpr}), None => iced::Element::from(iced::widget::text("QR payload is too large")) }`;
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
    const matchTarget = isScopedLocalStateInfo(
      val.path,
      ctx,
      val.source,
      val.index_var,
      val.key_expr,
    )
      ? emitStateReadExpr(val.path, ctx, val.source, val.index_var, val.key_expr)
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
  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");

  let expr = `iced::widget::text_editor(&${statePathExpr(contentProp.path, ctx, contentProp.source)})`;
  if (node.props.placeholder) {
    expr += `.placeholder(${emitStringRefExpr(node.props.placeholder, ctx)})`;
  }
  if (node.props.on_action && !isStaticDisabled && !isDynamicDisabled) {
    expr += `.on_action(${emitPayloadMessageClosure(node.props.on_action, "TextEditor", "onAction", ctx)})`;
  }
  if (ctx.hasAnyShortcuts && !isStaticDisabled) {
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
  const dyn = node.dynamic_styles;
  if (dyn?.width) expr += `.width(${emitDynamicPixels(dyn.width, ctx)})`;
  const height = readLength(node.props, "height", "TextEditor", ctx.parentAxis);
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;
  if (dyn?.max_height) expr += `.max_height(${emitDynamicPixels(dyn.max_height, ctx)})`;
  const padding = readPadding(node.props, "padding", "TextEditor");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;
  const size = readNumber(node.props, "size", "TextEditor");
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  else if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;
  const fontExpr = emitFontStruct(node.props, "TextEditor");
  if (fontExpr) expr += `.font(${fontExpr})`;
  const editorStyle = emitTextEditorStyle(node, ctx);
  expr += editorStyle.suffix;
  if (node.props.on_action && isDynamicDisabled) {
    const handler = emitPayloadMessageClosure(node.props.on_action, "TextEditor", "onAction", ctx);
    expr = `{ let __draki_ed = ${expr}; if !__draki_disabled { __draki_ed.on_action(${handler}) } else { __draki_ed } }`;
  }
  const lets = [...editorStyle.lets];
  if (isStaticDisabled) {
    expr = wrapIcedDisabledGuard(expr, "true");
  } else if (isDynamicDisabled && disabled) {
    lets.unshift(`let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")};`);
    expr = wrapIcedDisabledGuard(expr, "__draki_disabled");
  }
  return wrapWithPreludeLets(expr, lets);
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
    const scoped = isScopedLocalStateInfo(
      node.props.value.path,
      ctx,
      node.props.value.source,
      node.props.value.index_var,
      node.props.value.key_expr,
    );
    if (scoped) {
      const base = statePathExpr([scoped.decl.id], ctx, node.props.value.source);
      const keyRef =
        scoped.mode === "key"
          ? emitKeyRefExpr(scoped.keyExpr, ctx)
          : `&${assertIdent(scoped.indexVar, "loop index")}`;
      if (scoped.structField) {
        const rf =
          scoped.rustFieldPath && scoped.rustFieldPath.length > 0
            ? scoped.rustFieldPath.join(".")
            : assertIdent(toSnakeCase(scoped.structField.rust_name), "field");
        selectionExpr = `${base}.get(${keyRef}).map(|__s| &__s.${rf}).filter(|s| !s.is_empty())`;
      } else {
        selectionExpr = `${base}.get(${keyRef}).filter(|s| !s.is_empty())`;
      }
    } else {
      const valExpr = statePathExpr(node.props.value.path, ctx, node.props.value.source);
      selectionExpr = `(!${valExpr}.is_empty()).then_some(&${valExpr})`;
    }
  }
  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");
  const noopMsg = ctx.mode.kind === "routed_page" ? "RouteEvent::Noop" : "AppMessage::Noop";
  const selectedWrap = ctx.trackComboBoxFocus
    ? (e: string) => `__DrakiComboBoxMsg::Selected(${e})`
    : undefined;
  const innerWrap = ctx.trackComboBoxFocus
    ? (e: string) => `__DrakiComboBoxMsg::Inner(${e})`
    : undefined;

  const onSelected = isStaticDisabled
    ? `|_| ${selectedWrap ? selectedWrap(noopMsg) : noopMsg}`
    : emitPayloadClosureWithDisabled(handlerProp, "ComboBox", "onSelect", ctx, {
        ...(isDynamicDisabled ? { disabledVar: "__draki_disabled" } : {}),
        ...(selectedWrap ? { wrapOutput: selectedWrap } : {}),
      });
  let expr = `iced::widget::combo_box(${stateRef}, ${placeholder}, ${selectionExpr}, ${onSelected})`;
  if (node.props.on_query_change) {
    const onInput = isStaticDisabled
      ? `|_| ${innerWrap ? innerWrap(noopMsg) : noopMsg}`
      : emitPayloadClosureWithDisabled(node.props.on_query_change, "ComboBox", "onQueryChange", ctx, {
          ...(isDynamicDisabled ? { disabledVar: "__draki_disabled" } : {}),
          ...(innerWrap ? { wrapOutput: innerWrap } : {}),
        });
    expr += `.on_input(${onInput})`;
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
  const dyn = node.dynamic_styles;
  const width = readLength(node.props, "width", "ComboBox", ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  const padding = readPadding(node.props, "padding", "ComboBox");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  if (ctx.trackComboBoxFocus) {
    expr = `__DrakiComboBoxFocus::new(${expr})`;
  }
  if (isStaticDisabled) {
    return wrapIcedDisabledGuard(expr, "true");
  }
  if (isDynamicDisabled && disabled) {
    return `{ let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")}; ${wrapIcedDisabledGuard(expr, "__draki_disabled")} }`;
  }
  return expr;
}
