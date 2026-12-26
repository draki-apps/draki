import type { IrNode } from "@draki/core";
import { StaticEvalError } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitNegatedBoolExpr,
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

export function emitInput(node: IrNode, ctx: EmitViewContext): string {
  const placeholder = emitStringRefExpr(node.props.placeholder, ctx, `""`);
  const value = emitStringRefExpr(node.props.value, ctx, `""`);
  let expr = `iced::widget::text_input(${placeholder}, ${value})`;

  const explicitId = readString(node.props, "id", "Input");
  let widgetId = explicitId;
  if (ctx.inputIdCollector && ctx.loopItemOwned === undefined) {
    if (!widgetId) {
      widgetId = `__draki_in_${ctx.inputIdCollector.prefix}_${ctx.inputIdCollector.next++}`;
    }
    if (!ctx.inputIdCollector.ids.includes(widgetId)) {
      ctx.inputIdCollector.ids.push(widgetId);
    }
  }
  if (widgetId) expr += `.id(iced::widget::Id::new(${escapeRustString(widgetId)}))`;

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

  const padding = readPadding(node.props, "padding", "Input");
  if (padding) expr += `.padding(${emitPadding(padding)})`;

  const width = readLength(node.props, "width", "Input");
  if (width) expr += `.width(${emitLength(width)})`;

  const size = readNumber(node.props, "size", "Input");
  if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;

  const fontExpr = emitFontStruct(node.props, "Input");
  if (fontExpr) expr += `.font(${fontExpr})`;

  expr += emitInputStyle(node);
  return expr;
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

  const size = readNumber(node.props, "size", kind);
  if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;

  const spacing = readNumber(node.props, "spacing", kind);
  if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;

  const width = readLength(node.props, "width", kind);
  if (width) expr += `.width(${emitLength(width)})`;

  expr += kind === "Checkbox" ? emitCheckboxStyle(node) : emitSwitchStyle(node);
  return expr;
}

export function emitSlider(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Slider") ?? 0;
  const max = readNumber(node.props, "max", "Slider") ?? 100;
  const valueExpr = emitFloatValueExpr(node.props.value, ctx, formatFloat(min));
  const onChange = node.props.on_change;
  if (!onChange) throw new StaticEvalError(`<Slider> requires an "onChange" message handler.`);
  const handler = emitPayloadMessageClosure(onChange, "Slider", "onChange", ctx);
  let expr = `iced::widget::slider(${formatFloat(min)}..=${formatFloat(max)}, ${valueExpr}, ${handler})`;

  const step = readNumber(node.props, "step", "Slider");
  if (step !== undefined) expr += `.step(${formatFloat(step)})`;

  const width = readLength(node.props, "width", "Slider");
  if (width) expr += `.width(${emitLength(width)})`;

  const height = readLength(node.props, "height", "Slider");
  if (height && height.mode === "fixed") expr += `.height(${formatFloat(height.value)})`;

  expr += emitSliderStyle(node);
  return expr;
}

export function emitProgress(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Progress") ?? 0;
  const max = readNumber(node.props, "max", "Progress") ?? 100;
  const valueExpr = emitFloatValueExpr(node.props.value, ctx, formatFloat(min));
  let expr = `iced::widget::progress_bar(${formatFloat(min)}..=${formatFloat(max)}, ${valueExpr})`;

  const width = readLength(node.props, "width", "Progress");
  if (width) expr += `.length(${emitLength(width)})`;

  const girth = readNumber(node.props, "girth", "Progress");
  if (girth !== undefined) expr += `.girth(${formatFloat(girth)})`;

  expr += emitProgressStyle(node);
  return expr;
}

export function emitSelect(node: IrNode, ctx: EmitViewContext): string {
  const opts = node.props.options;
  if (!opts) throw new StaticEvalError(`<Select> requires an "options" prop.`);
  const handlerProp = node.props.on_change ?? node.props.on_select;
  if (!handlerProp) {
    throw new StaticEvalError(`<Select> requires an "onChange" (or "onSelect") handler.`);
  }

  let optionsExpr: string;
  let selectedExpr: string;
  let handlerExpr: string;

  if (opts.kind === "string_list") {
    optionsExpr = `&[${opts.values.map(escapeRustString).join(", ")}][..]`;
    selectedExpr = node.props.value ? `Some(${emitAsStrExpr(node.props.value, ctx)})` : "None";
    handlerExpr = emitPayloadMessageClosure(handlerProp, "Select", "onChange", ctx, "v.to_string()");
  } else if (opts.kind === "state") {
    optionsExpr = `&${statePathExpr(opts.path, ctx, opts.source)}[..]`;
    selectedExpr = node.props.value
      ? `Some(${emitAsStrExpr(node.props.value, ctx)}.to_string())`
      : "None";
    handlerExpr = emitPayloadMessageClosure(handlerProp, "Select", "onChange", ctx, "v");
  } else {
    throw new StaticEvalError(`<Select options={...}> must be string[] or state binding.`);
  }

  let expr = `iced::widget::pick_list(${optionsExpr}, ${selectedExpr}, ${handlerExpr})`;
  if (node.props.placeholder) {
    expr += `.placeholder(${emitStringRefExpr(node.props.placeholder, ctx)})`;
  }
  const width = readLength(node.props, "width", "Select");
  if (width) expr += `.width(${emitLength(width)})`;
  const padding = readPadding(node.props, "padding", "Select");
  if (padding) expr += `.padding(${emitPadding(padding)})`;
  return expr;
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
  const handler = emitPayloadMessageClosure(handlerProp, "Radio", "onSelect", ctx, "v.to_string()");
  let expr = `iced::widget::radio(${labelExpr}, ${valueExpr}, ${selectedExpr}, ${handler})`;

  const size = readNumber(node.props, "size", "Radio");
  if (size !== undefined) expr += `.size(${formatIntOrFloat(size)})`;
  const spacing = readNumber(node.props, "spacing", "Radio");
  if (spacing !== undefined) expr += `.spacing(${formatIntOrFloat(spacing)})`;
  const width = readLength(node.props, "width", "Radio");
  if (width) expr += `.width(${emitLength(width)})`;
  return expr;
}
