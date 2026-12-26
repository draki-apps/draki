import {
  StaticEvalError,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { applyGpuiStyles } from "../style_emit.ts";
import {
  emitAppMessageExpr,
  emitGpuiClickClosure,
  emitGpuiMouseDownClosure,
  emitPayloadAppMessageExpr,
} from "./actions.ts";
import {
  allocElementIdExpr,
  allocInputKeyExpr,
  emitDevToolsDivExpr,
  internImage,
  internSvg,
  wrapDevToolsStyleExpr,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import { emitIrExpr } from "./expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitOwnedStringExpr,
} from "./messages.ts";
import {
  escapeRustString,
  formatFloat,
  readBool,
  readNumber,
  readString,
  statePathExpr,
} from "./primitives.ts";
import { emitSingleOrColElement } from "./widgets_basic.ts";

export function emitInput(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", "Input");
  const keyExpr = allocInputKeyExpr("input", explicitId, ctx);
  const valueExpr = emitAsStrExpr(node.props.value, ctx);
  const placeholderExpr = emitAsStrExpr(node.props.placeholder, ctx);
  const maskedExpr = node.props.secure ? emitBoolExpr(node.props.secure, ctx, "secure") : "false";
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;

  const onChange = node.props.on_change;
  const onChangeCb = onChange
    ? `Some(Box::new(|app: &mut App, val: String, window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(${emitPayloadAppMessageExpr(onChange, "Input", "onChange", ctx, "val")}, window, cx); }))`
    : "None";

  const onSubmit = node.props.on_submit;
  const onSubmitCb = onSubmit
    ? `{ let __draki_submit_msg = ${emitAppMessageExpr(onSubmit, "Input", "onSubmit", ctx)}; Some(Box::new(move |app: &mut App, window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(__draki_submit_msg.clone(), window, cx); })) }`
    : "None";

  const appearance = readBool(node.props, "appearance", node.tag);
  const bordered = readBool(node.props, "bordered", node.tag);
  const cleanable = readBool(node.props, "cleanable", node.tag);

  let inputChain = "gpui_component::input::Input::new(&__draki_input_state)";
  if (appearance !== undefined) inputChain += `.appearance(${appearance})`;
  if (bordered !== undefined) inputChain += `.bordered(${bordered})`;
  if (cleanable !== undefined) inputChain += `.cleanable(${cleanable})`;
  if (disabledExpr) inputChain += `.disabled(${disabledExpr})`;

  const wrapped = applyGpuiStyles(
    `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().child(${inputChain})`,
    node,
    ctx,
    { axisMode: "none" },
  );

  return `{ let __draki_input_state = inputs.ensure_input(${keyExpr}, ${valueExpr}, ${placeholderExpr}, ${maskedExpr}, window, cx, ${onChangeCb}, ${onSubmitCb}); ${wrapped}.into_any_element() }`;
}

export function emitTextEditor(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", "TextEditor");
  const keyExpr = allocInputKeyExpr("textarea", explicitId, ctx);
  const contentVal = node.props.content;
  const valueExpr = contentVal
    ? emitAsStrExpr(contentVal, ctx)
    : escapeRustString(readString(node.props, "initial_value", "TextEditor") ?? "");
  const placeholderExpr = emitAsStrExpr(node.props.placeholder, ctx);

  const onAction = node.props.on_action;
  const onChangeCb = onAction
    ? `Some(Box::new(|app: &mut App, val: String, window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(${emitPayloadAppMessageExpr(onAction, "TextEditor", "onAction", ctx, "val")}, window, cx); }))`
    : "None";

  const textareaExpr =
    "gpui_component::input::Textarea::new(&__draki_textarea_state).h(gpui::relative(1.0_f32)).appearance(false).bordered(false)";
  const wrapped = applyGpuiStyles(
    `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().flex_1().child(${textareaExpr})`,
    node,
    ctx,
    { axisMode: "none" },
  );

  return `{ let __draki_textarea_state = inputs.ensure_textarea(${keyExpr}, ${valueExpr}, ${placeholderExpr}, window, cx, ${onChangeCb}); ${wrapped}.into_any_element() }`;
}

export function emitSwitch(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", node.tag);
  const idExpr = allocElementIdExpr("switch", explicitId, ctx, node.debug?.id);
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : "false";

  let expr = `gpui_component::switch::Switch::new(${idExpr}).checked(${checkedExpr})`;
  if (node.props.label) {
    expr += `.label(${emitOwnedStringExpr(node.props.label, ctx)})`;
  }
  if (node.props.disabled) {
    expr += `.disabled(${emitBoolExpr(node.props.disabled, ctx, "disabled")})`;
  }
  const onToggle = node.props.on_toggle;
  if (onToggle) {
    const msgExpr = emitPayloadAppMessageExpr(onToggle, node.tag, "onToggle", ctx, "*checked");
    expr += `.on_change({ let __draki_app = cx.entity(); move |checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
  }
  return `${wrapDevToolsStyleExpr(expr, node, ctx)}.into_any_element()`;
}

export function emitCheckbox(node: IrNode, ctx: EmitViewContext): string {
  const idExpr = allocElementIdExpr("checkbox", undefined, ctx, node.debug?.id);
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : "false";

  let expr = `gpui_component::checkbox::Checkbox::new(${idExpr}).checked(${checkedExpr})`;
  if (node.props.label) {
    expr += `.label(${emitOwnedStringExpr(node.props.label, ctx)})`;
  }
  if (node.props.disabled) {
    expr += `.disabled(${emitBoolExpr(node.props.disabled, ctx, "disabled")})`;
  }
  const onToggle = node.props.on_toggle;
  if (onToggle) {
    const msgExpr = emitPayloadAppMessageExpr(onToggle, "Checkbox", "onToggle", ctx, "*checked");
    expr += `.on_change({ let __draki_app = cx.entity(); move |checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
  }
  return `${wrapDevToolsStyleExpr(expr, node, ctx)}.into_any_element()`;
}

export function emitProgress(node: IrNode, ctx: EmitViewContext): string {
  const idExpr = allocElementIdExpr("progress", undefined, ctx, node.debug?.id);
  const min = readNumber(node.props, "min", "Progress") ?? 0;
  const max = readNumber(node.props, "max", "Progress") ?? 100;
  const span = Math.max(0.0001, max - min);
  const valExpr = emitFloatValueExpr(node.props.value, ctx);
  const pctExpr = `(((${valExpr}) - ${formatFloat(min)}) / ${formatFloat(span)} * 100.0_f32).clamp(0.0_f32, 100.0_f32)`;
  const base = `gpui_component::progress::Progress::new(${idExpr}).value(${pctExpr})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none" })}.into_any_element()`;
}

export function emitSlider(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Slider") ?? 0;
  const max = readNumber(node.props, "max", "Slider") ?? 100;
  const step = readNumber(node.props, "step", "Slider") ?? 1;
  const valExpr = emitFloatValueExpr(node.props.value, ctx);
  const span = Math.max(0.0001, max - min);
  const ratioExpr = `(((${valExpr}) - ${formatFloat(min)}) / ${formatFloat(span)}).clamp(0.0_f32, 1.0_f32)`;
  const decId = allocElementIdExpr("slider_dec", undefined, ctx);
  const incId = allocElementIdExpr("slider_inc", undefined, ctx);
  const onChange = node.props.on_change;

  const decClick = onChange
    ? `.on_click({ let __draki_app = cx.entity(); let __next = ((${valExpr}) - ${formatFloat(step)}).clamp(${formatFloat(min)}, ${formatFloat(max)}); move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${emitPayloadAppMessageExpr(onChange, "Slider", "onChange", ctx, "__next")}, window, cx)); } })`
    : "";
  const incClick = onChange
    ? `.on_click({ let __draki_app = cx.entity(); let __next = ((${valExpr}) + ${formatFloat(step)}).clamp(${formatFloat(min)}, ${formatFloat(max)}); move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${emitPayloadAppMessageExpr(onChange, "Slider", "onChange", ctx, "__next")}, window, cx)); } })`
    : "";

  const base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_row().items_center().gap(gpui::px(8.0_f32)).w_full().child(gpui::div().id(${decId}).px(gpui::px(6.0_f32)).py(gpui::px(2.0_f32)).rounded(gpui::px(6.0_f32)).cursor_pointer().child("-")${decClick}).child(gpui::div().flex_1().h(gpui::px(6.0_f32)).rounded_full().bg(if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.14_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.12_f32) }).overflow_hidden().child(gpui::div().h_full().w(gpui::relative(${ratioExpr})).rounded_full().bg(draki_gpui_core::rgb_u8(59, 130, 246)))).child(gpui::div().id(${incId}).px(gpui::px(6.0_f32)).py(gpui::px(2.0_f32)).rounded(gpui::px(6.0_f32)).cursor_pointer().child("+")${incClick})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "row" })}.into_any_element()`;
}

export function emitRadio(node: IrNode, ctx: EmitViewContext): string {
  const idExpr = allocElementIdExpr("radio", undefined, ctx, node.debug?.id);
  const labelExpr = emitOwnedStringExpr(node.props.label, ctx);
  const valueExpr = emitOwnedStringExpr(node.props.value, ctx);
  const selectedCond = node.props.selected
    ? `AsRef::<str>::as_ref(&(${emitAsStrExpr(node.props.selected, ctx)})) == AsRef::<str>::as_ref(&(${emitAsStrExpr(node.props.value, ctx)}))`
    : "false";
  const handler = node.props.on_select ?? node.props.on_change;
  const clickChain = handler
    ? `.on_click({ let __draki_app = cx.entity(); let __val = (${valueExpr}).to_string(); move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${emitPayloadAppMessageExpr(handler, "Radio", "onSelect", ctx, "__val.clone()")}, window, cx)); } })`
    : "";

  const dot = `gpui::div().w(gpui::px(14.0_f32)).h(gpui::px(14.0_f32)).rounded_full().border(gpui::px(1.5_f32)).border_color(if ${selectedCond} { draki_gpui_core::rgb_u8(59, 130, 246) } else { draki_gpui_core::rgba_f32(161, 161, 170, 0.7_f32) }).flex().items_center().justify_center().children(if ${selectedCond} { Some(gpui::div().w(gpui::px(6.0_f32)).h(gpui::px(6.0_f32)).rounded_full().bg(draki_gpui_core::rgb_u8(59, 130, 246)).into_any_element()) } else { None })`;
  const base = `gpui::div().id(${idExpr}).flex().flex_row().items_center().gap(gpui::px(8.0_f32)).cursor_pointer().child(${dot}).child(${labelExpr})${clickChain}`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "row" })}.into_any_element()`;
}

export function emitSelect(node: IrNode, ctx: EmitViewContext): string {
  const optionsVal = node.props.options;
  const optionsIter =
    optionsVal?.kind === "string_list"
      ? `[${optionsVal.values.map(escapeRustString).join(", ")}].into_iter().map(str::to_string)`
      : optionsVal?.kind === "state"
        ? `${statePathExpr(optionsVal.path, ctx, optionsVal.source)}.iter().cloned()`
        : optionsVal?.kind === "expr"
          ? `(${emitIrExpr(optionsVal.expr, ctx)}).into_iter()`
          : "std::iter::empty::<String>()";

  const selectedExpr = node.props.value ? emitAsStrExpr(node.props.value, ctx) : `""`;
  const handler = node.props.on_change ?? node.props.on_select;
  const baseId = allocElementIdExpr("select_opt", undefined, ctx);

  const clickArm = handler
    ? `.on_click({ let __draki_app = cx.entity(); let __opt_val = __opt.clone(); move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${emitPayloadAppMessageExpr(handler, "Select", "onChange", ctx, "__opt_val.clone()")}, window, cx)); } })`
    : "";

  const itemsExpr = `{ let mut __opts: Vec<gpui::AnyElement> = Vec::new(); let __selected = ${selectedExpr}; for (__opt_idx, __opt) in (${optionsIter}).enumerate() { let __active = __opt.as_str() == __selected; __opts.push(gpui::div().id((${baseId}, __opt_idx)).px(gpui::px(10.0_f32)).py(gpui::px(4.0_f32)).rounded(gpui::px(6.0_f32)).cursor_pointer().bg(if __active { draki_gpui_core::rgb_u8(59, 130, 246) } else if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.06_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.06_f32) }).text_color(if __active { draki_gpui_core::rgb_u8(255, 255, 255) } else if theme_mode.is_dark() { draki_gpui_core::rgb_u8(228, 228, 231) } else { draki_gpui_core::rgb_u8(24, 24, 27) }).child(__opt.clone())${clickArm}.into_any_element()); } __opts }`;
  const base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_row().flex_wrap().gap(gpui::px(4.0_f32)).children(${itemsExpr})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "row" })}.into_any_element()`;
}

export function emitTooltip(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const idExpr = allocElementIdExpr("tooltip", undefined, ctx, node.debug?.id);
  const content = node.props.content;
  const child = emitSingleOrColElement(node.children, "Tooltip", ctx, emitNode);
  if (!content || content.kind === "node") {
    return `gpui::div().id(${idExpr}).child(${child}).into_any_element()`;
  }
  const tipStr = emitOwnedStringExpr(content, ctx);
  return `gpui::div().id(${idExpr}).tooltip({ let __tip = (${tipStr}).to_string(); move |window, cx| gpui_component::tooltip::Tooltip::new(__tip.clone()).build(window, cx) }).child(${child}).into_any_element()`;
}

export function emitImage(node: IrNode, ctx: EmitViewContext): string {
  const src = node.props.src;
  const handle = node.props.handle;
  let imgSource: string;
  if (src?.kind === "image_asset") {
    imgSource = internImage(src.file_name, ctx);
  } else if (handle?.kind === "state") {
    imgSource = `${statePathExpr(handle.path, ctx, handle.source)}.clone()`;
  } else {
    throw new StaticEvalError(`<Image> requires src="..." or handle={state.img}.`);
  }

  let base = `gpui::img(${imgSource})`;
  const fit = readString(node.props, "content_fit", "Image");
  if (fit) {
    const map: Record<string, string> = {
      contain: "Contain",
      cover: "Cover",
      fill: "Fill",
      none: "None",
      "scale-down": "ScaleDown",
    };
    const variant = map[fit] ?? "Contain";
    base += `.object_fit(gpui::ObjectFit::${variant})`;
  }
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none" })}.into_any_element()`;
}

export function emitSvg(node: IrNode, ctx: EmitViewContext): string {
  const xml = readString(node.props, "content", "Svg");
  if (!xml) throw new StaticEvalError(`<Svg> requires static "content" SVG XML string.`);
  const constName = internSvg(xml, ctx);
  const base = `gpui::svg().data(${constName})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none" })}.into_any_element()`;
}

export function emitMarkdown(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", node.tag);
  const idExpr = allocElementIdExpr("md", explicitId, ctx, node.debug?.id);
  let sourceExpr: string;
  if (node.props.source) {
    sourceExpr = emitOwnedStringExpr(node.props.source, ctx);
  } else if (node.props.items?.kind === "state") {
    sourceExpr = `${statePathExpr(node.props.items.path, ctx, node.props.items.source)}.clone()`;
  } else if (node.props.content?.kind === "string") {
    sourceExpr = escapeRustString(node.props.content.value);
  } else {
    sourceExpr = `""`;
  }

  let viewExpr = `draki_gpui_core::render_markdown(${idExpr}, ${sourceExpr})`;
  const selectable = readBool(node.props, "selectable", node.tag);
  if (selectable !== undefined) {
    viewExpr += `.selectable(${selectable})`;
  }
  return `${applyGpuiStyles(viewExpr, node, ctx, { axisMode: "none" })}.into_any_element()`;
}

export function emitMouseArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const idExpr = allocElementIdExpr("mouse", undefined, ctx, node.debug?.id);
  let base = `gpui::div().id(${idExpr}).flex().flex_col()`;

  const cursor = readString(node.props, "cursor", "MouseArea");
  if (cursor) {
    const cursorMap: Record<string, string> = {
      idle: ".cursor_default()",
      pointer: ".cursor_pointer()",
      grab: ".cursor_grab()",
      grabbing: ".cursor_grabbing()",
      text: ".cursor_text()",
      crosshair: ".cursor_crosshair()",
      "not-allowed": ".cursor_not_allowed()",
    };
    if (cursorMap[cursor]) base += cursorMap[cursor];
  }

  if (node.props.on_press) {
    const msg = emitAppMessageExpr(node.props.on_press, "MouseArea", "onClick", ctx);
    base += `.on_click(${emitGpuiClickClosure(msg)})`;
  }
  if (node.props.on_right_press) {
    const msg = emitAppMessageExpr(node.props.on_right_press, "MouseArea", "onRightClick", ctx);
    base += `.on_mouse_down(gpui::MouseButton::Right, ${emitGpuiMouseDownClosure(msg)})`;
  }
  if (node.props.on_middle_press) {
    const msg = emitAppMessageExpr(node.props.on_middle_press, "MouseArea", "onMiddleClick", ctx);
    base += `.on_mouse_down(gpui::MouseButton::Middle, ${emitGpuiMouseDownClosure(msg)})`;
  }
  if (node.props.on_enter || node.props.on_exit) {
    const enterArm = node.props.on_enter
      ? `{ let __m = ${emitAppMessageExpr(node.props.on_enter, "MouseArea", "onEnter", ctx)}; __draki_app.update(cx, |this, cx| this.dispatch(__m, window, cx)); }`
      : "";
    const exitArm = node.props.on_exit
      ? `{ let __m = ${emitAppMessageExpr(node.props.on_exit, "MouseArea", "onExit", ctx)}; __draki_app.update(cx, |this, cx| this.dispatch(__m, window, cx)); }`
      : "";
    base += `.on_hover({ let __draki_app = cx.entity(); move |hovered: &bool, window, cx| { if *hovered { ${enterArm} } else { ${exitArm} } } })`;
  }

  base += `.child(${emitSingleOrColElement(node.children, "MouseArea", ctx, emitNode)})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none" })}.into_any_element()`;
}

export function emitTable(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.table_spec;
  if (!spec || spec.kind !== "table_spec") {
    throw new StaticEvalError(`<Table> is missing lowered table_spec.`);
  }
  const padX = readNumber(node.props, "padding_x", "Table") ?? 12;
  const padY = readNumber(node.props, "padding_y", "Table") ?? 8;

  const headerCells = spec.columns.map((col) => {
    const content = col.header_node
      ? emitNode(col.header_node, ctx)
      : `gpui::div().text_size(gpui::px(12.0_f32)).font_weight(gpui::FontWeight::SEMIBOLD).child(${escapeRustString(col.header_text ?? "")}).into_any_element()`;
    return `gpui::div().flex_1().px(gpui::px(${formatFloat(padX)})).py(gpui::px(${formatFloat(padY)})).child(${content})`;
  });

  const headerRow = `gpui::div().flex().flex_row().w_full().border_b(gpui::px(1.0_f32)).border_color(if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.1_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.1_f32) })${headerCells.map((c) => `.child(${c})`).join("")}`;

  let rowsExpr: string;
  if (spec.rows_state) {
    const depth = ctx.loopIndexVars?.length ?? 0;
    const idxVar = depth === 0 ? "index" : `index_${depth}`;
    const innerCtx: EmitViewContext = {
      ...ctx,
      loopIndexVars: [...(ctx.loopIndexVars ?? []), idxVar],
    };
    const cells = spec.columns.map((col) => {
      const cellEl = col.cell ? emitNode(col.cell, innerCtx) : "gpui::div().into_any_element()";
      return `gpui::div().flex_1().px(gpui::px(${formatFloat(padX)})).py(gpui::px(${formatFloat(padY)})).child(${cellEl})`;
    });
    const iter = `${statePathExpr(spec.rows_state, ctx, spec.rows_state_source)}.iter()`;
    rowsExpr = `{ let mut __rows: Vec<gpui::AnyElement> = Vec::new(); #[allow(unused_variables)] for (${idxVar}, row) in (${iter}).enumerate() { __rows.push(gpui::div().flex().flex_row().w_full().border_b(gpui::px(1.0_f32)).border_color(if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.06_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.06_f32) })${cells.map((c) => `.child(${c})`).join("")}.into_any_element()); } __rows }`;
  } else {
    const count = spec.static_row_count ?? 0;
    const rows: string[] = [];
    for (let r = 0; r < count; r++) {
      const cells = spec.columns.map((col) => {
        const cellNode = col.static_cells?.[r];
        const cellEl = cellNode ? emitNode(cellNode, ctx) : "gpui::div().into_any_element()";
        return `gpui::div().flex_1().px(gpui::px(${formatFloat(padX)})).py(gpui::px(${formatFloat(padY)})).child(${cellEl})`;
      });
      rows.push(
        `gpui::div().flex().flex_row().w_full()${cells.map((c) => `.child(${c})`).join("")}.into_any_element()`,
      );
    }
    rowsExpr = `vec![${rows.join(", ")}]`;
  }

  const base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().w_full().child(${headerRow}).children(${rowsExpr})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "column" })}.into_any_element()`;
}

export function emitPaneGrid(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const spec = node.props.pane_grid_spec;
  if (!spec || spec.kind !== "pane_grid_spec") {
    throw new StaticEvalError(`<PaneGrid> is missing lowered pane_grid_spec.`);
  }
  const axis = readString(node.props, "axis", "PaneGrid") ?? "vertical";
  const idExpr = allocElementIdExpr("pane_grid", undefined, ctx);
  const groupFn =
    axis === "horizontal"
      ? `gpui_component::v_resizable(${idExpr})`
      : `gpui_component::h_resizable(${idExpr})`;

  const panels = spec.panes.map((pane) => {
    const body = emitNode(pane.body, ctx);
    return `.child(gpui_component::resizable_panel().child(${body}))`;
  });

  const base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().size_full().child(${groupFn}${panels.join("")})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none" })}.into_any_element()`;
}

export function emitComboBox(node: IrNode, ctx: EmitViewContext): string {
  const adapted: IrNode = {
    ...node,
    tag: "Select",
    props: {
      ...node.props,
      options: (node.props.options ?? node.props.state) as IrValue,
    },
  };
  return emitSelect(adapted, ctx);
}

export function emitQrCode(node: IrNode, ctx: EmitViewContext): string {
  const payload = node.props.data
    ? emitAsStrExpr(node.props.data, ctx)
    : emitAsStrExpr(node.props.value, ctx);
  const base = `${emitDevToolsDivExpr(node, ctx)}.p(gpui::px(12.0_f32)).rounded(gpui::px(8.0_f32)).border(gpui::px(1.0_f32)).border_color(draki_gpui_core::rgba_f32(161, 161, 170, 0.35_f32)).child(format!("QR: {}", ${payload}))`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none" })}.into_any_element()`;
}
