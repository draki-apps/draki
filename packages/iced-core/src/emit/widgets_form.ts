import type { IrNode, IrValue } from "@draki/core";
import { StaticEvalError } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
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
} from "./primitives.ts";
import {
  emitCheckboxStyle,
  emitInputStyle,
  emitProgressStyle,
  emitSliderStyle,
  emitSwitchStyle,
} from "./widgets_style.ts";

function noopMsgExpr(ctx: EmitViewContext): string {
  return ctx.mode.kind === "routed_page" ? "RouteEvent::Noop" : "AppMessage::Noop";
}

export function emitInput(node: IrNode, ctx: EmitViewContext): string {
  const placeholder = emitStringRefExpr(node.props.placeholder, ctx, `""`);
  const value = emitStringRefExpr(node.props.value, ctx, `""`);
  let expr = `iced::widget::text_input(${placeholder}, ${value})`;

  const explicitId = readString(node.props, "id", "Input");
  const focusId = explicitId ?? (ctx.devtools ? node.debug?.testId : undefined);
  if (focusId) expr += `.id(iced::widget::Id::new(${escapeRustString(focusId)}))`;

  const disabled = node.props.disabled;
  const onChange = node.props.on_change;
  if (onChange) {
    if (!disabled || (disabled.kind === "boolean" && !disabled.value)) {
      expr += `.on_input(${emitPayloadMessageClosure(onChange, "Input", "onChange", ctx)})`;
    } else if (disabled.kind !== "boolean") {
      const negated = emitNegatedBoolExpr(disabled, ctx, "disabled");
      expr += `.on_input_maybe((${negated}).then_some(${emitPayloadMessageClosure(onChange, "Input", "onChange", ctx)}))`;
    }
  }

  const onSubmit = node.props.on_submit;
  if (onSubmit) expr += `.on_submit(${emitUnitMessageExpr(onSubmit, "Input", "onSubmit", ctx)})`;

  const secure = node.props.secure;
  if (secure) expr += `.secure(${emitBoolExpr(secure, ctx, "secure")})`;

  const dyn = node.dynamic_styles;
  const padding = readPadding(node.props, "padding", "Input");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;

  const width = readLength(node.props, "width", "Input");
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  const size = readNumber(node.props, "size", "Input");
  if (dyn?.size) expr += `.size(${emitDynamicPixels(dyn.size, ctx, 1)})`;
  else if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;

  const fontExpr = emitFontStruct(node.props, "Input");
  if (fontExpr) expr += `.font(${fontExpr})`;

  const inputStyle = emitInputStyle(node, ctx);
  expr += inputStyle.suffix;
  return wrapWithPreludeLets(expr, inputStyle.lets);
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

  const width = readLength(node.props, "width", kind);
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
  if (!onChange) throw new StaticEvalError(`<Slider> requires an "onChange" message handler.`);

  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");
  const handler = isStaticDisabled
    ? `|_| ${noopMsgExpr(ctx)}`
    : isDynamicDisabled
      ? emitPayloadClosureWithDisabled(onChange, "Slider", "onChange", ctx, {
          disabledVar: "__draki_disabled",
        })
      : emitPayloadMessageClosure(onChange, "Slider", "onChange", ctx);
  let expr = `iced::widget::slider(${formatFloat(min)}..=${formatFloat(max)}, ${valueExpr}, ${handler})`;

  const dyn = node.dynamic_styles;
  const step = readNumber(node.props, "step", "Slider");
  if (step !== undefined) expr += `.step(${formatFloat(step)})`;

  const width = readLength(node.props, "width", "Slider");
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  const height = readLength(node.props, "height", "Slider");
  if (dyn?.height) expr += `.height(${emitDynamicPixels(dyn.height, ctx)})`;
  else if (height && height.mode === "fixed") expr += `.height(${formatFloat(height.value)})`;

  const sliderStyle = emitSliderStyle(node, ctx);
  expr += sliderStyle.suffix;
  const lets = [...sliderStyle.lets];
  if (isDynamicDisabled && disabled) {
    lets.unshift(`let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")};`);
  }
  return wrapWithPreludeLets(expr, lets);
}

export function emitProgress(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Progress") ?? 0;
  const max = readNumber(node.props, "max", "Progress") ?? 100;
  const valueExpr = emitFloatValueExpr(node.props.value, ctx, formatFloat(min));
  let expr = `iced::widget::progress_bar(${formatFloat(min)}..=${formatFloat(max)}, ${valueExpr})`;

  const dyn = node.dynamic_styles;
  const width = readLength(node.props, "width", "Progress");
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
  if (!opts) throw new StaticEvalError(`<Select> requires an "options" prop.`);
  const handlerProp = node.props.on_change ?? node.props.on_select;
  if (!handlerProp) {
    throw new StaticEvalError(`<Select> requires an "onChange" (or "onSelect") handler.`);
  }

  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");

  let optionsExpr: string;
  let selectedExpr: string;
  let handlerExpr: string;

  if (opts.kind === "string_list") {
    optionsExpr = `&[${opts.values.map(escapeRustString).join(", ")}][..]`;
    selectedExpr = node.props.value ? `Some(${emitAsStrExpr(node.props.value, ctx)})` : "None";
    handlerExpr = isStaticDisabled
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
    selectedExpr = node.props.value ? emitSelectedOwnedOption(node.props.value, ctx) : "None";
    handlerExpr = isStaticDisabled
      ? `|_| ${noopMsgExpr(ctx)}`
      : emitPayloadClosureWithDisabled(handlerProp, "Select", "onChange", ctx, {
          argExpr: "v",
          ...(isDynamicDisabled ? { disabledVar: "__draki_disabled" } : {}),
        });
  } else {
    throw new StaticEvalError(`<Select options={...}> must be string[] or state binding.`);
  }

  let expr = `iced::widget::pick_list(${optionsExpr}, ${selectedExpr}, ${handlerExpr})`;
  if (node.props.placeholder) {
    expr += `.placeholder(${emitStringRefExpr(node.props.placeholder, ctx)})`;
  }
  const dyn = node.dynamic_styles;
  const width = readLength(node.props, "width", "Select");
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  const padding = readPadding(node.props, "padding", "Select");
  if (dyn?.padding) expr += `.padding(${emitDynamicPixels(dyn.padding, ctx)})`;
  else if (padding) expr += `.padding(${emitPadding(padding)})`;
  if (isDynamicDisabled && disabled) {
    return `{ let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")}; ${expr} }`;
  }
  return expr;
}

/**
 * `pick_list` over `&[String]` needs `Option<impl Borrow<String>>`: borrow an unscoped
 * `String` state field (`Some(&state.x)`) instead of allocating `.to_string()` each frame.
 */
function emitSelectedOwnedOption(value: IrValue, ctx: EmitViewContext): string {
  if (
    value.kind === "state" &&
    !isScopedLocalStateInfo(value.path, ctx, value.source, value.index_var, value.key_expr)
  ) {
    const decl = lookupLocalStateDecl(value.path, ctx, value.source);
    if (decl === undefined || decl.kind === "string") {
      return `Some(&${statePathExpr(value.path, ctx, value.source)})`;
    }
  }
  return `Some(${emitAsStrExpr(value, ctx)}.to_string())`;
}

export function emitRadio(node: IrNode, ctx: EmitViewContext): string {
  const labelExpr = emitStringRefExpr(node.props.label, ctx, `""`);
  const valProp = node.props.value;
  if (!valProp || valProp.kind !== "string") {
    throw new StaticEvalError(`<Radio> requires a static string "value" prop.`);
  }
  const valueExpr = escapeRustString(valProp.value);
  const selectedExpr = node.props.selected
    ? `Some(${emitAsStrExpr(node.props.selected, ctx)})`
    : "None";
  const handlerProp = node.props.on_select ?? node.props.on_change;
  if (!handlerProp) {
    throw new StaticEvalError(`<Radio> requires an "onSelect" (or "onChange") handler.`);
  }
  const disabled = node.props.disabled;
  const isStaticDisabled = disabled?.kind === "boolean" && disabled.value;
  const isDynamicDisabled = Boolean(disabled && disabled.kind !== "boolean");
  const handler = isStaticDisabled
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
  const width = readLength(node.props, "width", "Radio");
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  if (isDynamicDisabled && disabled) {
    return `{ let __draki_disabled = ${emitBoolExpr(disabled, ctx, "disabled")}; ${expr} }`;
  }
  return expr;
}
