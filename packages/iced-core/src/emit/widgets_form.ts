import type { IrNode, IrValue } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import { resolveDataTypography } from "./data_style.ts";
import { emitDynamicFixedLength, emitDynamicPixels, wrapWithPreludeLets } from "./dynamic_style.ts";
import { emitStateReadExpr } from "./expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitNegatedBoolExpr,
  emitPayloadClosureWithDisabled,
  emitPayloadMessageClosure,
  emitStringRefExpr,
  emitUnitMessageExpr,
} from "./messages.ts";
import {
  emitFontStruct,
  emitLength,
  emitPadding,
  escapeRustString,
  formatFloat,
  formatIntOrFloat,
  isScopedLocalStateInfo,
  lookupLocalStateDecl,
  readLength,
  readNumber,
  readPadding,
  readString,
  statePathExpr,
  wrapIcedDisabledGuard,
} from "./primitives.ts";
import {
  emitCheckboxStyle,
  emitInputStyle,
  emitProgressStyle,
  emitRadioStyle,
  emitSelectStyle,
  emitSliderStyle,
  emitSwitchStyle,
} from "./widgets_style.ts";

function noopMsgExpr(ctx: EmitViewContext): string {
  return ctx.mode.kind === "routed_page" ? "RouteEvent::Noop" : "AppMessage::Noop";
}

function wrapInputFocusObserver(
  expr: string,
  onFocusExpr: string | null,
  onBlurExpr: string | null,
): string {
  const fOpt = onFocusExpr ? `Some(${onFocusExpr})` : "None";
  const bOpt = onBlurExpr ? `Some(${onBlurExpr})` : "None";
  return [
    "{",
    "fn __draki_input_focus_wrap<'a, M: 'a + Clone>(",
    "    child: impl Into<iced::Element<'a, M>>,",
    "    on_focus: Option<M>,",
    "    on_blur: Option<M>,",
    ") -> iced::Element<'a, M> {",
    "    #[derive(Default)]",
    "    struct __DrakiFocusState { prev_focused: bool }",
    "    struct __DrakiProbeFocus { focused: bool }",
    "    impl iced::advanced::widget::Operation for __DrakiProbeFocus {",
    "        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {",
    "            operate(self);",
    "        }",
    "        fn focusable(&mut self, _id: Option<&iced::advanced::widget::Id>, _bounds: iced::Rectangle, state: &mut dyn iced::advanced::widget::operation::Focusable) {",
    "            if state.is_focused() { self.focused = true; }",
    "        }",
    "    }",
    "    struct __DrakiFocusWrap<'a, M> {",
    "        child: iced::Element<'a, M>,",
    "        on_focus: Option<M>,",
    "        on_blur: Option<M>,",
    "    }",
    "    impl<M: Clone> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for __DrakiFocusWrap<'_, M> {",
    "        fn size(&self) -> iced::Size<iced::Length> { self.child.as_widget().size() }",
    "        fn size_hint(&self) -> iced::Size<iced::Length> { self.child.as_widget().size_hint() }",
    "        fn tag(&self) -> iced::advanced::widget::tree::Tag { iced::advanced::widget::tree::Tag::of::<__DrakiFocusState>() }",
    "        fn state(&self) -> iced::advanced::widget::tree::State { iced::advanced::widget::tree::State::new(__DrakiFocusState::default()) }",
    "        fn children(&self) -> Vec<iced::advanced::widget::Tree> { vec![iced::advanced::widget::Tree::new(&self.child)] }",
    "        fn diff(&self, tree: &mut iced::advanced::widget::Tree) { tree.diff_children(std::slice::from_ref(&self.child)); }",
    "        fn layout(&mut self, tree: &mut iced::advanced::widget::Tree, renderer: &iced::Renderer, limits: &iced::advanced::layout::Limits) -> iced::advanced::layout::Node {",
    "            self.child.as_widget_mut().layout(&mut tree.children[0], renderer, limits)",
    "        }",
    "        fn operate(&mut self, tree: &mut iced::advanced::widget::Tree, layout: iced::advanced::Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn iced::advanced::widget::Operation) {",
    "            self.child.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);",
    "        }",
    "        fn update(&mut self, tree: &mut iced::advanced::widget::Tree, event: &iced::Event, layout: iced::advanced::Layout<'_>, cursor: iced::mouse::Cursor, renderer: &iced::Renderer, clipboard: &mut dyn iced::advanced::Clipboard, shell: &mut iced::advanced::Shell<'_, M>, viewport: &iced::Rectangle) {",
    "            self.child.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);",
    "            let mut probe = __DrakiProbeFocus { focused: false };",
    "            self.child.as_widget_mut().operate(&mut tree.children[0], layout, renderer, &mut probe);",
    "            let st = tree.state.downcast_mut::<__DrakiFocusState>();",
    "            if !st.prev_focused && probe.focused {",
    "                if let Some(msg) = &self.on_focus { shell.publish(msg.clone()); shell.request_redraw(); }",
    "            } else if st.prev_focused && !probe.focused {",
    "                if let Some(msg) = &self.on_blur { shell.publish(msg.clone()); shell.request_redraw(); }",
    "            }",
    "            st.prev_focused = probe.focused;",
    "        }",
    "        fn mouse_interaction(&self, tree: &iced::advanced::widget::Tree, layout: iced::advanced::Layout<'_>, cursor: iced::mouse::Cursor, viewport: &iced::Rectangle, renderer: &iced::Renderer) -> iced::mouse::Interaction {",
    "            self.child.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)",
    "        }",
    "        fn draw(&self, tree: &iced::advanced::widget::Tree, renderer: &mut iced::Renderer, theme: &iced::Theme, style: &iced::advanced::renderer::Style, layout: iced::advanced::Layout<'_>, cursor: iced::mouse::Cursor, viewport: &iced::Rectangle) {",
    "            self.child.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);",
    "        }",
    "        fn overlay<'b>(&'b mut self, tree: &'b mut iced::advanced::widget::Tree, layout: iced::advanced::Layout<'b>, renderer: &iced::Renderer, viewport: &iced::Rectangle, translation: iced::Vector) -> Option<iced::advanced::overlay::Element<'b, M, iced::Theme, iced::Renderer>> {",
    "            self.child.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)",
    "        }",
    "    }",
    "    iced::Element::new(__DrakiFocusWrap { child: child.into(), on_focus, on_blur })",
    "}",
    `__draki_input_focus_wrap(${expr}, ${fOpt}, ${bOpt})`,
    "}",
  ].join("\n");
}

export function emitInput(node: IrNode, ctx: EmitViewContext): string {
  const placeholder = emitStringRefExpr(node.props.placeholder, ctx, `""`);
  const value = emitStringRefExpr(node.props.value, ctx, `""`);
  let expr = `iced::widget::text_input(${placeholder}, ${value})`;

  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");
  const negatedDisabled =
    isDynamicDisabled && disabled ? "!__draki_disabled" : undefined;

  const explicitId = readString(node.props, "id", "Input");
  const focusId = explicitId ?? (ctx.devtools ? node.debug?.testId : undefined);
  if (focusId && !isStaticDisabled && !isDynamicDisabled) {
    expr += `.id(iced::widget::Id::new(${escapeRustString(focusId)}))`;
  }

  const onChange = node.props.on_change;
  if (onChange) {
    if (!disabled || (disabled.kind === "boolean" && !disabled.value)) {
      expr += `.on_input(${emitPayloadMessageClosure(onChange, "Input", "onChange", ctx)})`;
    } else if (negatedDisabled) {
      expr += `.on_input_maybe((${negatedDisabled}).then_some(${emitPayloadMessageClosure(onChange, "Input", "onChange", ctx)}))`;
    }
  } else if (!isStaticDisabled) {
    if (!negatedDisabled) {
      expr += `.on_input(|_| ${noopMsgExpr(ctx)})`;
    } else {
      expr += `.on_input_maybe((${negatedDisabled}).then_some(|_| ${noopMsgExpr(ctx)}))`;
    }
  }

  const onSubmit = node.props.on_submit;
  if (onSubmit && !isStaticDisabled) {
    const submitMsg = emitUnitMessageExpr(onSubmit, "Input", "onSubmit", ctx);
    if (!negatedDisabled) {
      expr += `.on_submit(${submitMsg})`;
    } else {
      expr += `.on_submit_maybe((${negatedDisabled}).then_some(${submitMsg}))`;
    }
  }

  const secure = node.props.secure;
  if (secure) expr += `.secure(${emitBoolExpr(secure, ctx, "secure")})`;

  const dyn = node.dynamic_styles;
  const padding = readPadding(node.props, "padding", "Input");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;

  const width = readLength(node.props, "width", "Input", ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  const size = readNumber(node.props, "size", "Input");
  const dataTypo = resolveDataTypography(node, ctx, size);
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  else if (dataTypo.sizeExpr) expr += `.size(${dataTypo.sizeExpr})`;
  else if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;

  const fontExpr = dataTypo.fontExpr ?? emitFontStruct(node.props, "Input");
  if (fontExpr) expr += `.font(${fontExpr})`;

  const inputStyle = emitInputStyle(node, ctx);
  expr += inputStyle.suffix;
  if (focusId && isDynamicDisabled) {
    expr = `{ let __draki_in = ${expr}; if !__draki_disabled { __draki_in.id(iced::widget::Id::new(${escapeRustString(focusId)})) } else { __draki_in } }`;
  }

  let outExpr = expr;
  if (node.props.on_focus || node.props.on_blur) {
    const onFocusExpr = node.props.on_focus
      ? emitUnitMessageExpr(node.props.on_focus, "Input", "onFocus", ctx)
      : null;
    const onBlurExpr = node.props.on_blur
      ? emitUnitMessageExpr(node.props.on_blur, "Input", "onBlur", ctx)
      : null;
    outExpr = wrapInputFocusObserver(outExpr, onFocusExpr, onBlurExpr);
  }
  const lets = [...dataTypo.lets, ...inputStyle.lets];
  if (isStaticDisabled) {
    outExpr = wrapIcedDisabledGuard(outExpr, "true");
  } else if (isDynamicDisabled && disabled) {
    lets.unshift(`let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")};`);
    outExpr = wrapIcedDisabledGuard(outExpr, "__draki_disabled");
  }
  return wrapWithPreludeLets(outExpr, lets);
}

export function emitToggleControl(
  node: IrNode,
  kind: "Checkbox" | "Switch",
  ctx: EmitViewContext,
): string {
  const checked = node.props.checked ? emitBoolExpr(node.props.checked, ctx, "checked") : "false";
  const fnName = kind === "Checkbox" ? "checkbox" : "toggler";
  let expr = `iced::widget::${fnName}(${checked})`;

  if (node.props.label) expr += `.label(${emitStringRefExpr(node.props.label, ctx)})`;

  const disabled = node.props.disabled;
  const onToggle = node.props.on_toggle;
  if (onToggle) {
    if (!disabled || (disabled.kind === "boolean" && !disabled.value)) {
      expr += `.on_toggle(${emitPayloadMessageClosure(onToggle, kind, "onToggle", ctx)})`;
    } else if (disabled.kind !== "boolean") {
      const negated = emitNegatedBoolExpr(disabled, ctx, "disabled");
      expr += `.on_toggle_maybe((${negated}).then_some(${emitPayloadMessageClosure(onToggle, kind, "onToggle", ctx)}))`;
    }
  }

  const dyn = node.dynamic_styles;
  const size = readNumber(node.props, "size", kind);
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  else if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;

  const spacing = readNumber(node.props, "spacing", kind);
  if (dyn?.spacing) expr += `.spacing(${emitDynamicPixels(dyn.spacing, ctx)})`;
  else if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;

  const width = readLength(node.props, "width", kind, ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  const toggleStyle =
    kind === "Checkbox" ? emitCheckboxStyle(node, ctx) : emitSwitchStyle(node, ctx);
  expr += toggleStyle.suffix;
  return wrapWithPreludeLets(expr, toggleStyle.lets);
}

export function emitSlider(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Slider") ?? 0;
  const max = readNumber(node.props, "max", "Slider") ?? 100;
  const valueExpr = emitFloatValueExpr(node.props.value, ctx, formatFloat(min));
  const onChange = node.props.on_change;

  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");
  const isIntSetter =
    onChange?.kind === "local_setter" &&
    ctx.autoMessages?.decls.find((d) => d.id === onChange.field)?.kind === "int";
  const argExpr = isIntSetter ? "v.round() as i32" : "v";
  const handler =
    !onChange || isStaticDisabled
      ? `|_| ${noopMsgExpr(ctx)}`
      : isDynamicDisabled
        ? emitPayloadClosureWithDisabled(onChange, "Slider", "onChange", ctx, {
            argExpr,
            disabledVar: "__draki_disabled",
          })
        : emitPayloadMessageClosure(onChange, "Slider", "onChange", ctx, argExpr);
  let expr = `iced::widget::slider(${formatFloat(min)}..=${formatFloat(max)}, ${valueExpr}, ${handler})`;

  const dyn = node.dynamic_styles;
  const step = readNumber(node.props, "step", "Slider");
  if (step !== undefined) expr += `.step(${formatFloat(step)})`;

  const width = readLength(node.props, "width", "Slider", ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  const height = readLength(node.props, "height", "Slider", ctx.parentAxis);
  if (dyn?.height) expr += `.height(${emitDynamicPixels(dyn.height, ctx)})`;
  else if (height && height.mode === "fixed") expr += `.height(${formatFloat(height.value)})`;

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

export function emitProgress(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Progress") ?? 0;
  const max = readNumber(node.props, "max", "Progress") ?? 100;
  const valueExpr = emitFloatValueExpr(node.props.value, ctx, formatFloat(min));
  let expr = `iced::widget::progress_bar(${formatFloat(min)}..=${formatFloat(max)}, ${valueExpr})`;

  const dyn = node.dynamic_styles;
  const width = readLength(node.props, "width", "Progress", ctx.parentAxis);
  if (dyn?.width) expr += `.length(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.length(${emitLength(width)})`;

  const girth = readNumber(node.props, "girth", "Progress");
  if (dyn?.height) expr += `.girth(${emitDynamicPixels(dyn.height, ctx)})`;
  else if (girth !== undefined) expr += `.girth(${formatFloat(girth)})`;

  const progressStyle = emitProgressStyle(node, ctx);
  expr += progressStyle.suffix;
  return wrapWithPreludeLets(expr, progressStyle.lets);
}

export function emitSelect(node: IrNode, ctx: EmitViewContext): string {
  const opts = node.props.options;
  const handlerProp = node.props.on_change ?? node.props.on_select;

  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");

  let optionsExpr: string;
  let selectedExpr: string;
  let handlerExpr: string;

  if (!opts || opts.kind === "string_list") {
    const values = opts?.kind === "string_list" ? opts.values : [];
    const allowsEmpty = values.includes("");
    optionsExpr = `&[${values.map(escapeRustString).join(", ")}][..]`;
    if (!node.props.value) {
      selectedExpr = "None";
    } else if (allowsEmpty) {
      selectedExpr = `Some(${emitAsStrExpr(node.props.value, ctx)})`;
    } else if (node.props.value.kind === "string") {
      selectedExpr =
        node.props.value.value === "" ? "None" : `Some(${escapeRustString(node.props.value.value)})`;
    } else {
      selectedExpr = `{ let __draki_sel: &str = ${emitAsStrExpr(node.props.value, ctx)}; (!__draki_sel.is_empty()).then_some(__draki_sel) }`;
    }
    handlerExpr =
      !handlerProp || isStaticDisabled
        ? `|_| ${noopMsgExpr(ctx)}`
        : emitPayloadClosureWithDisabled(handlerProp, "Select", "onChange", ctx, {
            argExpr: "v.to_string()",
            ...(isDynamicDisabled ? { disabledVar: "__draki_disabled" } : {}),
          });
  } else if (opts.kind === "state") {
    optionsExpr = isScopedLocalStateInfo(
      opts.path,
      ctx,
      opts.source,
      opts.index_var,
      opts.key_expr,
    )
      ? emitStateReadExpr(opts.path, ctx, opts.source, opts.index_var, opts.key_expr)
      : `&${statePathExpr(opts.path, ctx, opts.source)}[..]`;
    const hasPlaceholder = Boolean(node.props.placeholder);
    selectedExpr = node.props.value
      ? emitSelectedOwnedOption(node.props.value, optionsExpr, hasPlaceholder, ctx)
      : "None";
    handlerExpr =
      !handlerProp || isStaticDisabled
        ? `|_| ${noopMsgExpr(ctx)}`
        : emitPayloadClosureWithDisabled(handlerProp, "Select", "onChange", ctx, {
            argExpr: "v",
            ...(isDynamicDisabled ? { disabledVar: "__draki_disabled" } : {}),
          });
  } else {
    optionsExpr = "&[][..]";
    selectedExpr = "None";
    handlerExpr = `|_| ${noopMsgExpr(ctx)}`;
  }

  let expr = `iced::widget::pick_list(${optionsExpr}, ${selectedExpr}, ${handlerExpr})`;
  if (node.props.placeholder) {
    expr += `.placeholder(${emitStringRefExpr(node.props.placeholder, ctx)})`;
  }
  const dyn = node.dynamic_styles;
  const width = readLength(node.props, "width", "Select", ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  const padding = readPadding(node.props, "padding", "Select");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;
  const selectStyle = emitSelectStyle(node, ctx);
  expr += selectStyle.suffix;
  const lets = [...selectStyle.lets];
  if (isStaticDisabled) {
    expr = wrapIcedDisabledGuard(expr, "true");
  } else if (isDynamicDisabled && disabled) {
    lets.unshift(`let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")};`);
    expr = wrapIcedDisabledGuard(expr, "__draki_disabled");
  }
  return wrapWithPreludeLets(expr, lets);
}

/**
 * `pick_list` over `&[String]` needs `Option<impl Borrow<String>>`: borrow an unscoped
 * `String` state field (`Some(&state.x)`) instead of allocating `.to_string()` each frame.
 */
function emitSelectedOwnedOption(
  value: IrValue,
  optionsExpr: string,
  hasPlaceholder: boolean,
  ctx: EmitViewContext,
): string {
  if (
    value.kind === "state" &&
    !isScopedLocalStateInfo(value.path, ctx, value.source, value.index_var, value.key_expr)
  ) {
    const decl = lookupLocalStateDecl(value.path, ctx, value.source);
    if (decl === undefined || decl.kind === "string") {
      const refExpr = `&${statePathExpr(value.path, ctx, value.source)}`;
      if (!hasPlaceholder) {
        return `Some(${refExpr})`;
      }
      return `{ let __draki_sel: &String = ${refExpr}; (!__draki_sel.is_empty() || (${optionsExpr}).iter().any(|o| o.is_empty())).then_some(__draki_sel) }`;
    }
  }
  if (!hasPlaceholder) {
    return `Some(${emitAsStrExpr(value, ctx)}.to_string())`;
  }
  if (value.kind === "string") {
    return value.value === ""
      ? `if (${optionsExpr}).iter().any(|o| o.is_empty()) { Some(String::new()) } else { None }`
      : `Some(${escapeRustString(value.value)}.to_string())`;
  }
  return `{ let __draki_sel: &str = ${emitAsStrExpr(value, ctx)}; (!__draki_sel.is_empty() || (${optionsExpr}).iter().any(|o| o.is_empty())).then_some(__draki_sel.to_string()) }`;
}

export function emitRadio(node: IrNode, ctx: EmitViewContext): string {
  const labelExpr = emitStringRefExpr(node.props.label, ctx, `""`);
  const valProp = node.props.value;
  const valueExpr = valProp ? emitAsStrExpr(valProp, ctx, `""`) : `""`;
  const selectedExpr = node.props.selected
    ? `Some(${emitAsStrExpr(node.props.selected, ctx)})`
    : node.props.checked
      ? `if ${emitBoolExpr(node.props.checked, ctx, "checked")} { Some(${valueExpr}) } else { None }`
      : "None";
  const handlerProp = node.props.on_select ?? node.props.on_change;
  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");
  const handler =
    !handlerProp || isStaticDisabled
      ? `|_| ${noopMsgExpr(ctx)}`
      : emitPayloadClosureWithDisabled(handlerProp, "Radio", "onSelect", ctx, {
          argExpr: "v.to_string()",
          ...(isDynamicDisabled ? { disabledVar: "__draki_disabled" } : {}),
        });
  let expr = `iced::widget::radio(${labelExpr}, ${valueExpr}, ${selectedExpr}, ${handler})`;

  const dyn = node.dynamic_styles;
  const size = readNumber(node.props, "size", "Radio");
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  else if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;
  const spacing = readNumber(node.props, "spacing", "Radio");
  if (dyn?.spacing) expr += `.spacing(${emitDynamicPixels(dyn.spacing, ctx)})`;
  else if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;
  const width = readLength(node.props, "width", "Radio", ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  const radioStyle = emitRadioStyle(node, ctx);
  expr += radioStyle.suffix;
  const lets = [...radioStyle.lets];
  if (isStaticDisabled) {
    expr = wrapIcedDisabledGuard(expr, "true");
  } else if (isDynamicDisabled && disabled) {
    lets.unshift(`let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")};`);
    expr = wrapIcedDisabledGuard(expr, "__draki_disabled");
  }
  return wrapWithPreludeLets(expr, lets);
}
