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
  emitGpuiStopPropClosure,
  emitPayloadAppMessageBinding,
  isStaticAppMessageExpr,
  isUnitActionValue,
  takeLazyGpuiClosurePlan,
} from "./actions.ts";
import {
  allocElementIdExpr,
  allocInputKeyExpr,
  emitDevToolsDivExpr,
  internImage,
  internSvg,
  minifySvgXml,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import { emitIrExpr, emitStatePathExpr, resolveUiStateField } from "./expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitOwnedStringExpr,
  emitSharedStringExpr,
} from "./messages.ts";
import {
  diffDarkProps,
  emitGpuiColor,
  escapeRustString,
  formatFloat,
  loopItemExpr,
  readBool,
  readColor,
  readLength,
  readNumber,
  readRadius,
  readString,
} from "./primitives.ts";
import { OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT } from "./outline.ts";
import { emitSingleOrColElement, maybeOutlineGpuiNode } from "./widgets_basic.ts";

function emitUnitAppCallbackOpt(
  handler: IrValue | undefined,
  tag: string,
  propName: string,
  ctx: EmitViewContext,
  extraParamSig: string,
  varIdent: string,
): string {
  if (!handler) return "None";
  const msgExpr = emitAppMessageExpr(handler, tag, propName, ctx);
  const plan = takeLazyGpuiClosurePlan(msgExpr);
  if (plan) {
    const pre = plan.preLets.length > 0 ? `${plan.preLets.join(" ")} ` : "";
    const inner = `Some(Box::new(move |app: &mut App,${extraParamSig} window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(${plan.lazyMsgExpr}, window, cx); }))`;
    return pre ? `{ ${pre}${inner} }` : inner;
  }
  if (isStaticAppMessageExpr(msgExpr)) {
    return `Some(Box::new(move |app: &mut App,${extraParamSig} window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(${msgExpr}, window, cx); }))`;
  }
  return `{ let ${varIdent} = ${msgExpr}; Some(Box::new(move |app: &mut App,${extraParamSig} window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(${varIdent}.clone(), window, cx); })) }`;
}

function emitStringCallbackOpt(
  handler: IrValue | undefined,
  tag: string,
  propName: string,
  ctx: EmitViewContext,
): string {
  if (!handler) return "None";
  if (isUnitActionValue(handler)) {
    return emitUnitAppCallbackOpt(handler, tag, propName, ctx, " _val: String,", "__draki_cb_msg");
  }
  const { preLet, msgExpr } = emitPayloadAppMessageBinding(handler, tag, propName, ctx, "val");
  const inner = `Some(Box::new(move |app: &mut App, val: String, window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(${msgExpr}, window, cx); }))`;
  return preLet ? `{ ${preLet}${inner} }` : inner;
}

export function emitInput(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", "Input");
  const keyExpr = allocInputKeyExpr("input", explicitId, ctx);
  const valueExpr = emitAsStrExpr(node.props.value, ctx);
  const placeholderExpr = emitAsStrExpr(node.props.placeholder, ctx);
  const maskedExpr = node.props.secure ? emitBoolExpr(node.props.secure, ctx, "secure") : "false";
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;

  const onChangeCb = emitStringCallbackOpt(node.props.on_change, "Input", "onChange", ctx);

  const onSubmit = node.props.on_submit;
  let onSubmitCb = "None";
  if (onSubmit) {
    const onSubmitMsg = emitAppMessageExpr(onSubmit, "Input", "onSubmit", ctx);
    const submitPlan = takeLazyGpuiClosurePlan(onSubmitMsg);
    if (submitPlan && (ctx.loopIndexVars?.length ?? 0) > 0) {
      const pre = submitPlan.preLets.length > 0 ? `${submitPlan.preLets.join(" ")} ` : "";
      const inner = `Some(Box::new(move |app: &mut App, window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(${submitPlan.lazyMsgExpr}, window, cx); }))`;
      onSubmitCb = pre ? `{ ${pre}${inner} }` : inner;
    } else {
      onSubmitCb = `{ let __draki_submit_msg = ${onSubmitMsg}; Some(Box::new(move |app: &mut App, window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(__draki_submit_msg.clone(), window, cx); })) }`;
    }
  }

  const onFocus = node.props.on_focus;
  const onFocusCb = emitUnitAppCallbackOpt(onFocus, "Input", "onFocus", ctx, "", "__draki_focus_msg");

  const onBlur = node.props.on_blur;
  const onBlurCb = emitUnitAppCallbackOpt(onBlur, "Input", "onBlur", ctx, "", "__draki_blur_msg");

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
    { axisMode: "none", hoverable: true },
  );

  const testIdAlias =
    ctx.devtools && node.debug?.testId && node.debug.testId !== explicitId
      ? node.debug.testId
      : undefined;
  const focusAliasStmts = [explicitId, testIdAlias]
    .filter((alias): alias is string => Boolean(alias))
    .map((alias) => ` inputs.register_focus_alias(${escapeRustString(alias)}, ${keyExpr});`)
    .join("");

  if (onFocus || onBlur) {
    const rawIdExpr = explicitId ? `Some(${escapeRustString(explicitId)})` : "None";
    const extraAliasStmt = testIdAlias
      ? ` inputs.register_focus_alias(${escapeRustString(testIdAlias)}, ${keyExpr});`
      : "";
    return `{ let __draki_input_state = inputs.ensure_input_with_events(${keyExpr}, ${rawIdExpr}, ${valueExpr}, ${placeholderExpr}, ${maskedExpr}, window, cx, ${onChangeCb}, ${onSubmitCb}, ${onFocusCb}, ${onBlurCb});${extraAliasStmt} ${wrapped}.into_any_element() }`;
  }

  return `{ let __draki_input_state = inputs.ensure_input(${keyExpr}, ${valueExpr}, ${placeholderExpr}, ${maskedExpr}, window, cx, ${onChangeCb}, ${onSubmitCb});${focusAliasStmts} ${wrapped}.into_any_element() }`;
}

export function emitTextEditor(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", "TextEditor");
  const keyExpr = allocInputKeyExpr("textarea", explicitId, ctx);
  const contentVal = node.props.content;
  const valueExpr = contentVal
    ? emitAsStrExpr(contentVal, ctx)
    : escapeRustString(readString(node.props, "initial_value", "TextEditor") ?? "");
  const placeholderExpr = emitAsStrExpr(node.props.placeholder, ctx);

  const onChangeCb = emitStringCallbackOpt(node.props.on_action, "TextEditor", "onAction", ctx);

  const textareaExpr =
    "gpui_component::input::Textarea::new(&__draki_textarea_state).h(gpui::relative(1.0_f32)).appearance(false).bordered(false)";
  const wrapped = applyGpuiStyles(
    `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().flex_1().child(${textareaExpr})`,
    node,
    ctx,
    { axisMode: "none", hoverable: true },
  );
  const aliasStmt = [
    explicitId,
    ctx.devtools && node.debug?.testId && node.debug.testId !== explicitId
      ? node.debug.testId
      : undefined,
  ]
    .filter((alias): alias is string => Boolean(alias))
    .map((alias) => ` inputs.register_focus_alias(${escapeRustString(alias)}, ${keyExpr});`)
    .join("");

  return `{ let __draki_textarea_state = inputs.ensure_textarea(${keyExpr}, ${valueExpr}, ${placeholderExpr}, window, cx, ${onChangeCb});${aliasStmt} ${wrapped}.into_any_element() }`;
}

function emitGpuiStopMouseDownClosure(msgExpr: string): string {
  return emitGpuiStopPropClosure(msgExpr);
}

function mapGpuiComponentSize(size: number): string {
  if (size <= 14) return "gpui_component::Size::XSmall";
  if (size <= 18) return "gpui_component::Size::Small";
  if (size <= 24) return "gpui_component::Size::Medium";
  return "gpui_component::Size::Large";
}

export function emitSwitch(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", node.tag);
  const idExpr = allocElementIdExpr("switch", explicitId, ctx, node.debug?.uid);
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : "false";
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;

  let expr = `gpui_component::switch::Switch::new(${idExpr}).checked(${checkedExpr})`;
  if (node.props.label) {
    expr += `.label(${emitSharedStringExpr(node.props.label, ctx)})`;
  }
  if (disabledExpr) {
    expr += `.disabled(${disabledExpr})`;
  }
  const size = readNumber(node.props, "size", node.tag);
  if (size !== undefined) {
    expr = `gpui_component::Sizable::with_size(${expr}, ${mapGpuiComponentSize(size)})`;
  }
  const onToggle = node.props.on_toggle;
  if (onToggle) {
    if (isUnitActionValue(onToggle)) {
      const msgExpr = emitAppMessageExpr(onToggle, node.tag, "onToggle", ctx);
      const plan = takeLazyGpuiClosurePlan(msgExpr);
      if (plan) {
        const pre = plan.preLets.length > 0 ? `${plan.preLets.join(" ")} ` : "";
        expr += `.on_change({ let __draki_app = cx.entity(); ${pre}move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${plan.lazyMsgExpr}, window, cx)); } })`;
      } else if (isStaticAppMessageExpr(msgExpr)) {
        expr += `.on_change({ let __draki_app = cx.entity(); move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
      } else {
        expr += `.on_change({ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } })`;
      }
    } else {
      const { preLet, msgExpr } = emitPayloadAppMessageBinding(
        onToggle,
        node.tag,
        "onToggle",
        ctx,
        "*checked",
      );
      expr += `.on_change({ let __draki_app = cx.entity(); ${preLet}move |checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
    }
  }
  return `${applyGpuiStyles(expr, node, ctx, { axisMode: "none", hoverable: false, disabledExpr })}.into_any_element()`;
}

export function emitCheckbox(node: IrNode, ctx: EmitViewContext): string {
  const idExpr = allocElementIdExpr("checkbox", undefined, ctx, node.debug?.uid);
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : "false";
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;

  let expr = `gpui_component::checkbox::Checkbox::new(${idExpr}).checked(${checkedExpr})`;
  if (node.props.label) {
    expr += `.label(${emitSharedStringExpr(node.props.label, ctx)})`;
  }
  if (disabledExpr) {
    expr += `.disabled(${disabledExpr})`;
  }
  const size = readNumber(node.props, "size", "Checkbox");
  if (size !== undefined) {
    expr = `gpui_component::Sizable::with_size(${expr}, ${mapGpuiComponentSize(size)})`;
  }
  const onToggle = node.props.on_toggle;
  if (onToggle) {
    if (isUnitActionValue(onToggle)) {
      const msgExpr = emitAppMessageExpr(onToggle, "Checkbox", "onToggle", ctx);
      const plan = takeLazyGpuiClosurePlan(msgExpr);
      if (plan) {
        const pre = plan.preLets.length > 0 ? `${plan.preLets.join(" ")} ` : "";
        expr += `.on_change({ let __draki_app = cx.entity(); ${pre}move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${plan.lazyMsgExpr}, window, cx)); } })`;
      } else if (isStaticAppMessageExpr(msgExpr)) {
        expr += `.on_change({ let __draki_app = cx.entity(); move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
      } else {
        expr += `.on_change({ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } })`;
      }
    } else {
      const { preLet, msgExpr } = emitPayloadAppMessageBinding(
        onToggle,
        "Checkbox",
        "onToggle",
        ctx,
        "*checked",
      );
      expr += `.on_change({ let __draki_app = cx.entity(); ${preLet}move |checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
    }
  }
  return `${applyGpuiStyles(expr, node, ctx, { axisMode: "none", hoverable: true, disabledExpr })}.into_any_element()`;
}

export function emitProgress(node: IrNode, ctx: EmitViewContext): string {
  const idExpr = allocElementIdExpr("progress", undefined, ctx, node.debug?.uid);
  const min = readNumber(node.props, "min", "Progress") ?? 0;
  const max = readNumber(node.props, "max", "Progress") ?? 100;
  const span = Math.max(0.0001, max - min);
  const valExpr = emitFloatValueExpr(node.props.value, ctx);
  const pctExpr = `(((${valExpr}) - ${formatFloat(min)}) / ${formatFloat(span)} * 100.0_f32).clamp(0.0_f32, 100.0_f32)`;
  const base = `gpui_component::progress::Progress::new(${idExpr}).value(${pctExpr})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none" })}.into_any_element()`;
}

export function emitSlider(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", "Slider");
  const keyExpr = allocInputKeyExpr("slider", explicitId, ctx);
  const min = readNumber(node.props, "min", "Slider") ?? 0;
  const max = readNumber(node.props, "max", "Slider") ?? 100;
  const step = readNumber(node.props, "step", "Slider") ?? 1;
  const valExpr = emitFloatValueExpr(node.props.value, ctx);
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  const onChange = node.props.on_change;

  let onChangeCb = "None";
  if (onChange) {
    if (isUnitActionValue(onChange)) {
      onChangeCb = emitUnitAppCallbackOpt(onChange, "Slider", "onChange", ctx, " _val: f32,", "__draki_slider_msg");
    } else {
      const isIntSetter =
        onChange.kind === "local_setter" &&
        ctx.autoMessages?.decls.find((d) => d.id === onChange.field)?.kind === "int";
      const payloadExpr = isIntSetter ? "val.round() as i32" : "val";
      const { preLet, msgExpr } = emitPayloadAppMessageBinding(
        onChange,
        "Slider",
        "onChange",
        ctx,
        payloadExpr,
      );
      const inner = `Some(Box::new(move |app: &mut App, val: f32, window: &mut gpui::Window, cx: &mut gpui::Context<App>| { app.dispatch(${msgExpr}, window, cx); }))`;
      onChangeCb = preLet ? `{ ${preLet}${inner} }` : inner;
    }
  }

  let sliderChain = "gpui_component::slider::Slider::new(&__draki_slider_state)";
  if (disabledExpr) sliderChain += `.disabled(${disabledExpr})`;
  const styled = applyGpuiStyles(sliderChain, node, ctx, { axisMode: "none" });
  const wrappedSlider = `draki_gpui_core::widgets::DrakiSlider::new(${styled}, &__draki_slider_state, ${disabledExpr ?? "false"})`;
  const aliasStmt = [
    explicitId,
    ctx.devtools && node.debug?.testId && node.debug.testId !== explicitId
      ? node.debug.testId
      : undefined,
  ]
    .filter((alias): alias is string => Boolean(alias))
    .map((alias) => ` inputs.register_focus_alias(${escapeRustString(alias)}, ${keyExpr});`)
    .join("");

  return `{ let __draki_slider_state = inputs.ensure_slider(${keyExpr}, ${formatFloat(min)}, ${formatFloat(max)}, ${formatFloat(step)}, ${valExpr}, window, cx, ${onChangeCb});${aliasStmt} ${wrappedSlider}.into_any_element() }`;
}

export function emitRadio(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", "Radio");
  const idExpr = allocElementIdExpr("radio", explicitId, ctx, node.debug?.uid);
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : node.props.selected
      ? `(${emitAsStrExpr(node.props.selected, ctx)}) == (${emitAsStrExpr(node.props.value, ctx)})`
      : "false";

  let expr = `gpui_component::radio::Radio::new(${idExpr}).checked(${checkedExpr})`;
  if (node.props.label) {
    expr += `.label(${emitSharedStringExpr(node.props.label, ctx)})`;
  }
  if (node.props.disabled) {
    expr += `.disabled(${emitBoolExpr(node.props.disabled, ctx, "disabled")})`;
  }
  const handler = node.props.on_select ?? node.props.on_change;
  if (handler) {
    if (isUnitActionValue(handler)) {
      const msgExpr = emitAppMessageExpr(handler, "Radio", "onSelect", ctx);
      const plan = takeLazyGpuiClosurePlan(msgExpr);
      if (plan) {
        const pre = plan.preLets.length > 0 ? `${plan.preLets.join(" ")} ` : "";
        expr += `.on_change({ let __draki_app = cx.entity(); ${pre}move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${plan.lazyMsgExpr}, window, cx)); } })`;
      } else if (isStaticAppMessageExpr(msgExpr)) {
        expr += `.on_change({ let __draki_app = cx.entity(); move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
      } else {
        expr += `.on_change({ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } })`;
      }
    } else {
      const valueExpr = emitOwnedStringExpr(node.props.value, ctx);
      const { preLet, msgExpr } = emitPayloadAppMessageBinding(
        handler,
        "Radio",
        "onSelect",
        ctx,
        "__val.clone()",
      );
      const ownedValue = valueExpr.endsWith(".to_string()") ? valueExpr : `(${valueExpr}).to_string()`;
      expr += `.on_change({ let __draki_app = cx.entity(); let __val = ${ownedValue}; ${preLet}move |_checked: &bool, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
    }
  }
  return `${applyGpuiStyles(expr, node, ctx, { axisMode: "none", hoverable: true })}.into_any_element()`;
}

const SELECT_BORROWABLE_VALUE_KINDS: ReadonlySet<IrValue["kind"]> = new Set<IrValue["kind"]>([
  "string",
  "state",
  "loop_item",
  "param",
  "route_pathname",
  "route_hash",
  "route_query",
  "route_error_message",
  "theme_name",
]);

/**
 * Emits the `let __draki_opts: &[String] = ...;` statement(s) for `inputs.ensure_select`
 * (`options: &[String]`), borrowing existing `Vec<String>` state and interning static literal
 * lists in a function-local `LazyLock` so no per-frame `Vec<String>` is allocated.
 */
function emitSelectOptionsStmts(
  optionsVal: IrValue | undefined,
  ctx: EmitViewContext,
): string {
  const borrowOwned = (vecExpr: string): string =>
    `let __draki_opts_owned: Vec<String> = ${vecExpr}; let __draki_opts: &[String] = &__draki_opts_owned;`;
  if (!optionsVal) return "let __draki_opts: &[String] = &[];";
  if (optionsVal.kind === "string_list") {
    if (optionsVal.values.length === 0) return "let __draki_opts: &[String] = &[];";
    const items = optionsVal.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
    return `static __DRAKI_OPTS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec![${items}]); let __draki_opts: &[String] = &__DRAKI_OPTS;`;
  }
  if (optionsVal.kind === "state") {
    const code = emitStatePathExpr(
      optionsVal.path,
      ctx,
      optionsVal.source,
      optionsVal.index_var,
      optionsVal.key_expr,
    );
    const info = resolveUiStateField(
      optionsVal.path,
      ctx,
      optionsVal.source,
      optionsVal.index_var,
      optionsVal.key_expr,
    );
    if (info?.fieldKind === "string_list") {
      return `let __draki_opts: &[String] = &(${code})[..];`;
    }
    return borrowOwned(`${code}.iter().map(|s| s.to_string()).collect()`);
  }
  if (optionsVal.kind === "loop_item") {
    return borrowOwned(
      `${loopItemExpr(optionsVal.var_name, optionsVal.path)}.iter().map(|s| s.to_string()).collect()`,
    );
  }
  if (optionsVal.kind === "expr") {
    return borrowOwned(`(${emitIrExpr(optionsVal.expr, ctx)}).iter().map(|s| s.to_string()).collect()`);
  }
  return "let __draki_opts: &[String] = &[];";
}

function emitSelectControl(
  node: IrNode,
  ctx: EmitViewContext,
  searchable: boolean,
): string {
  const tag = searchable ? "ComboBox" : "Select";
  const explicitId = readString(node.props, "id", tag);
  const keyExpr = allocInputKeyExpr(searchable ? "combobox" : "select", explicitId, ctx);
  const optionsVal = searchable
    ? (node.props.options ?? node.props.state)
    : node.props.options;
  const optionsStmts = emitSelectOptionsStmts(optionsVal, ctx);

  let selectedInit = "";
  let selectedArg = "None";
  if (node.props.value) {
    // Place-expression bindings borrow directly; computed expressions may yield temporaries
    // that must outlive the `&str`, so they stay owned.
    const borrowsPlace = SELECT_BORROWABLE_VALUE_KINDS.has(node.props.value.kind);
    const selectedBinding = borrowsPlace
      ? `let __draki_selected_ref: &str = ${emitAsStrExpr(node.props.value, ctx)};`
      : `let __draki_selected_val = ${emitOwnedStringExpr(node.props.value, ctx)}; let __draki_selected_ref: &str = AsRef::<str>::as_ref(&__draki_selected_val);`;
    selectedInit = ` ${selectedBinding} let __draki_selected = if __draki_selected_ref.is_empty() && !__draki_opts.iter().any(|o| o.is_empty()) { None } else { Some(__draki_selected_ref) };`;
    selectedArg = "__draki_selected";
  }

  const handler = searchable
    ? (node.props.on_select ?? node.props.on_change)
    : (node.props.on_change ?? node.props.on_select);
  const onSelectCb = emitStringCallbackOpt(
    handler,
    tag,
    searchable ? "onSelect" : "onChange",
    ctx,
  );
  const onQueryCb =
    searchable && node.props.on_query_change
      ? emitStringCallbackOpt(node.props.on_query_change, "ComboBox", "onQueryChange", ctx)
      : undefined;

  let selectChain = "gpui_component::select::Select::new(&__draki_select_state)";
  if (explicitId || (ctx.devtools && node.debug?.uid !== undefined)) {
    const elId = allocElementIdExpr(
      searchable ? "combobox" : "select",
      explicitId,
      ctx,
      node.debug?.uid,
    );
    selectChain += `.id(${elId})`;
  }
  if (node.props.placeholder) {
    selectChain += `.placeholder(${emitOwnedStringExpr(node.props.placeholder, ctx)})`;
  }
  if (node.props.disabled) {
    selectChain += `.disabled(${emitBoolExpr(node.props.disabled, ctx, "disabled")})`;
  }
  const styled = applyGpuiStyles(selectChain, node, ctx, { axisMode: "none" });
  const aliasStmt = [
    explicitId,
    ctx.devtools && node.debug?.testId && node.debug.testId !== explicitId
      ? node.debug.testId
      : undefined,
  ]
    .filter((alias): alias is string => Boolean(alias))
    .map((alias) => ` inputs.register_focus_alias(${escapeRustString(alias)}, ${keyExpr});`)
    .join("");

  const ensureCall = onQueryCb
    ? `inputs.ensure_select_with_query(${keyExpr}, __draki_opts, ${selectedArg}, ${searchable}, window, cx, ${onSelectCb}, ${onQueryCb})`
    : `inputs.ensure_select(${keyExpr}, __draki_opts, ${selectedArg}, ${searchable}, window, cx, ${onSelectCb})`;

  return `{ ${optionsStmts}${selectedInit} let __draki_select_state = ${ensureCall};${aliasStmt} ${styled}.into_any_element() }`;
}

export function emitSelect(node: IrNode, ctx: EmitViewContext): string {
  return emitSelectControl(node, ctx, false);
}

export function emitTooltip(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const idExpr = allocElementIdExpr("tooltip", undefined, ctx, node.debug?.uid);
  const content = node.props.content;
  const child = emitSingleOrColElement(node.children, "Tooltip", ctx, emitNode);
  if (!content) {
    return `gpui::div().id(${idExpr}).child(${child}).into_any_element()`;
  }
  const delay = readNumber(node.props, "delay", "Tooltip");
  const delayChain =
    delay !== undefined
      ? `.tooltip_show_delay(std::time::Duration::from_millis(${Math.max(0, Math.round(delay))}u64))`
      : "";

  if (content.kind === "node") {
    const captures: Array<{ name: string; init: string }> = [];
    const tooltipCtx: EmitViewContext = {
      ...ctx,
      devtools: false,
      hoistPool: undefined,
      inAppCx: true,
      tooltipCaptures: captures,
    };
    const contentEl = emitNode(content.node, tooltipCtx);
    const tooltipFactory =
      captures.length > 0
        ? `{ ${captures.map((c) => `let ${c.name} = ${c.init};`).join(" ")} draki_gpui_core::element_tooltip(move |window, cx| ${contentEl}) }`
        : `draki_gpui_core::element_tooltip(move |window, cx| ${contentEl})`;
    return `gpui::div().id(${idExpr}).tooltip(${tooltipFactory})${delayChain}.child(${child}).into_any_element()`;
  }

  if (content.kind === "string") {
    return `gpui::div().id(${idExpr}).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new(gpui::SharedString::new_static(${escapeRustString(content.value)})).build(window, cx))${delayChain}.child(${child}).into_any_element()`;
  }

  const tipShared = emitSharedStringExpr(content, ctx);
  return `gpui::div().id(${idExpr}).tooltip({ let __tip = ${tipShared}; move |window, cx| gpui_component::tooltip::Tooltip::new(__tip.clone()).build(window, cx) })${delayChain}.child(${child}).into_any_element()`;
}

const COMPACT_SVG_ALLOWED_PROPS: ReadonlySet<string> = new Set([
  "content",
  "width",
  "height",
  "color",
  "opacity",
  "flex_shrink",
  "test_id",
  "id",
]);

const COMPACT_SVG_DARK_PROPS: ReadonlySet<string> = new Set(["color", "opacity"]);

const COMPACT_IMG_ALLOWED_PROPS: ReadonlySet<string> = new Set([
  "src",
  "file_path",
  "handle",
  "content_fit",
  "width",
  "height",
  "radius",
  "opacity",
  "test_id",
  "id",
]);

function hasNoExtraStyleBuckets(node: IrNode): boolean {
  return (
    (!node.states || Object.keys(node.states).length === 0) &&
    (!node.data_styles || node.data_styles.length === 0) &&
    (!node.dynamic_styles || Object.keys(node.dynamic_styles).length === 0) &&
    (!node.dynamic_dark_styles || Object.keys(node.dynamic_dark_styles).length === 0) &&
    (!node.dynamic_states || Object.keys(node.dynamic_states).length === 0)
  );
}

function emitCompactGpuiLengthOpt(
  len: Extract<IrValue, { kind: "length" }> | undefined,
): string | undefined {
  if (!len) return "None";
  if (len.mode === "fixed") return `Some(gpui::Length::from(gpui::px(${formatFloat(len.value)})))`;
  if (len.mode === "fill") return "Some(gpui::Length::from(gpui::relative(1.0_f32)))";
  if (len.mode === "shrink") return "Some(gpui::Length::Auto)";
  return undefined;
}

function tryEmitCompactGpuiImg(
  node: IrNode,
  ctx: EmitViewContext,
  imgSource: string,
  fitVariant: string | undefined,
): string | undefined {
  if (!ctx.outliner || !hasNoExtraStyleBuckets(node)) return undefined;
  if (node.dark?.props && Object.keys(node.dark.props).length > 0) return undefined;
  for (const key of Object.keys(node.props)) {
    if (!COMPACT_IMG_ALLOWED_PROPS.has(key)) return undefined;
  }
  const widthExpr = emitCompactGpuiLengthOpt(readLength(node.props, "width", "Image"));
  const heightExpr = emitCompactGpuiLengthOpt(readLength(node.props, "height", "Image"));
  if (!widthExpr || !heightExpr) return undefined;

  const radius = readRadius(node.props, "radius", "Image");
  let radiusExpr = "None";
  if (radius !== undefined) {
    if (typeof radius === "number") {
      radiusExpr = `Some(gpui::px(${formatFloat(radius)}))`;
    } else if (
      radius.top_left === radius.top_right &&
      radius.top_right === radius.bottom_right &&
      radius.bottom_right === radius.bottom_left
    ) {
      radiusExpr = `Some(gpui::px(${formatFloat(radius.top_left)}))`;
    } else {
      return undefined;
    }
  }
  const opacity = readNumber(node.props, "opacity", "Image");
  const opacityExpr = opacity !== undefined ? `Some(${formatFloat(opacity)})` : "None";
  const fitExpr = fitVariant ? `Some(gpui::ObjectFit::${fitVariant})` : "None";
  const debugUid = ctx.devtools && !ctx.tooltipCaptures ? node.debug?.uid : undefined;
  if (debugUid !== undefined) {
    return `draki_gpui_core::render_img_compact_devtools((${imgSource}).into(), ${fitExpr}, ${widthExpr}, ${heightExpr}, ${radiusExpr}, ${opacityExpr}, ${debugUid}u32, devtools_active, devtools_hub)`;
  }
  return `draki_gpui_core::render_img_compact((${imgSource}).into(), ${fitExpr}, ${widthExpr}, ${heightExpr}, ${radiusExpr}, ${opacityExpr})`;
}

function tryEmitCompactGpuiSvg(
  node: IrNode,
  ctx: EmitViewContext,
  cacheKey: string,
  constName: string,
  themeArg: string,
): string | undefined {
  if (!ctx.outliner || !hasNoExtraStyleBuckets(node) || svgNeedsTransformation(node)) return undefined;
  for (const key of Object.keys(node.props)) {
    if (!COMPACT_SVG_ALLOWED_PROPS.has(key)) return undefined;
  }
  const flexShrink = readNumber(node.props, "flex_shrink", "Svg");
  if (flexShrink !== undefined && flexShrink !== 0) return undefined;

  const darkDiff = (node.dark?.props ? diffDarkProps(node.props, node.dark.props) : undefined) ?? {};
  for (const key of Object.keys(darkDiff)) {
    if (!COMPACT_SVG_DARK_PROPS.has(key)) return undefined;
  }

  const widthExpr = emitCompactGpuiLengthOpt(readLength(node.props, "width", "Svg"));
  const heightExpr = emitCompactGpuiLengthOpt(readLength(node.props, "height", "Svg"));
  if (!widthExpr || !heightExpr) return undefined;

  const darkCond = ctx.darkVarInScope ? "__draki_dark" : "theme_mode.is_dark()";
  const lightColor = readColor(node.props, "color", "Svg");
  const darkColor = readColor(darkDiff, "color", "Svg");
  const defaultColor = `gpui_component::ActiveTheme::theme(${themeArg}).foreground`;
  const lightColorExpr = lightColor ? emitGpuiColor(lightColor) : defaultColor;
  const colorExpr = darkColor
    ? `if ${darkCond} { ${emitGpuiColor(darkColor)} } else { ${lightColorExpr} }`
    : lightColorExpr;

  const lightOpacity = readNumber(node.props, "opacity", "Svg");
  const darkOpacity = readNumber(darkDiff, "opacity", "Svg");
  const lightOpExpr = lightOpacity !== undefined ? `Some(${formatFloat(lightOpacity)})` : "None";
  const opacityExpr =
    darkOpacity !== undefined
      ? `if ${darkCond} { Some(${formatFloat(darkOpacity)}) } else { ${lightOpExpr} }`
      : lightOpExpr;

  const keyLit = escapeRustString(cacheKey);
  const debugUid = ctx.devtools && !ctx.tooltipCaptures ? node.debug?.uid : undefined;
  if (debugUid !== undefined) {
    return `draki_gpui_core::render_svg_icon_devtools(${keyLit}, ${constName}, ${colorExpr}, ${widthExpr}, ${heightExpr}, ${opacityExpr}, ${debugUid}u32, devtools_active, devtools_hub)`;
  }
  return `draki_gpui_core::render_svg_icon(${keyLit}, ${constName}, ${colorExpr}, ${widthExpr}, ${heightExpr}, ${opacityExpr})`;
}

export function emitImage(node: IrNode, ctx: EmitViewContext): string {
  const filePath = node.props.file_path;
  const src = node.props.src;
  const handle = node.props.handle;
  let imgSource: string;
  if (filePath) {
    imgSource = `std::path::PathBuf::from(${emitAsStrExpr(filePath, ctx)})`;
  } else if (src?.kind === "image_asset") {
    imgSource = internImage(src.file_name, ctx);
  } else if (handle?.kind === "state") {
    imgSource = `${emitStatePathExpr(handle.path, ctx, handle.source, handle.index_var, handle.key_expr)}.clone()`;
  } else if (handle?.kind === "loop_item") {
    imgSource = `${loopItemExpr(handle.var_name, handle.path)}.clone()`;
  } else {
    throw new StaticEvalError(
      `<Image> requires src="...", filePath="...", or handle={state.img}.`,
    );
  }

  const fit = readString(node.props, "content_fit", "Image");
  let fitVariant: string | undefined;
  if (fit) {
    const map: Record<string, string> = {
      contain: "Contain",
      cover: "Cover",
      fill: "Fill",
      none: "None",
      "scale-down": "ScaleDown",
    };
    fitVariant = map[fit] ?? "Contain";
  }

  const compactImg = tryEmitCompactGpuiImg(node, ctx, imgSource, fitVariant);
  if (compactImg) return compactImg;

  let base = `gpui::img(${imgSource})`;
  if (fitVariant) {
    base += `.object_fit(gpui::ObjectFit::${fitVariant})`;
  }
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none", hoverable: true })}.into_any_element()`;
}

function svgNeedsTransformation(node: IrNode): boolean {
  const animate = node.props.animate;
  const animated =
    animate !== undefined && !(animate.kind === "string" && animate.value === "none");
  return (
    animated ||
    node.props.rotate !== undefined ||
    node.dynamic_styles?.rotate !== undefined ||
    node.dark?.props?.animate !== undefined ||
    node.dark?.props?.rotate !== undefined
  );
}

/** 64-bit FNV-1a hex digest used to key non-pooled inline SVG bytes uniquely. */
function fnv1a64Hex(input: string): string {
  let hash = 0xcbf29ce484222325n;
  const prime = 0x100000001b3n;
  const mask = 0xffffffffffffffffn;
  for (const byte of Buffer.from(input, "utf8")) {
    hash ^= BigInt(byte);
    hash = (hash * prime) & mask;
  }
  return hash.toString(16).padStart(16, "0");
}

/**
 * Static GPUI SVG cache key: unique per distinct SVG. Pooled `SVG_ICON_N` consts map to
 * `__draki_svg_N`; non-pooled inline bytes are keyed by a content digest.
 */
function staticSvgCacheKey(constName: string, xml: string): string {
  const pooled = /^SVG_ICON_([0-9A-Fa-f]+(?:_\d+)?)$/.exec(constName);
  return pooled ? `__draki_svg_${pooled[1]!.toLowerCase()}` : `__draki_svg_x${fnv1a64Hex(xml)}`;
}

export function emitSvg(node: IrNode, ctx: EmitViewContext): string {
  const rawXml = readString(node.props, "content", "Svg");
  if (!rawXml) throw new StaticEvalError(`<Svg> requires static "content" SVG XML string.`);
  const xml = minifySvgXml(rawXml);
  const constName = internSvg(xml, ctx);
  const themeArg = ctx.tooltipCaptures ? "cx" : "&**cx";
  const cacheKey = staticSvgCacheKey(constName, xml);
  const compactSvg = tryEmitCompactGpuiSvg(node, ctx, cacheKey, constName, themeArg);
  if (compactSvg) return compactSvg;
  // `DrakiStaticSvg` paints with an identity transform, so spinning / rotated icons keep the
  // `gpui::svg()` element (which supports `with_transformation`). Static icons use the
  // zero-copy `static_svg` element: no per-frame SipHash, `format!` cache key, or `Arc` copy.
  const elementExpr = svgNeedsTransformation(node)
    ? `gpui::svg().data(${constName})`
    : `draki_gpui_core::static_svg(gpui::SharedString::new_static(${escapeRustString(cacheKey)}), ${constName})`;
  // GPUI 0.3 `Svg::paint` (and `DrakiStaticSvg`) silently skip painting when `style.text.color`
  // is `None`. Default to the active theme foreground and prevent flex-row squishing; explicit
  // `text-*` utilities applied afterward override `.text_color(...)`.
  const hasExplicitColor = readColor(node.props, "color", "Svg") !== undefined;
  const base = hasExplicitColor
    ? `${elementExpr}.flex_shrink_0()`
    : `${elementExpr}.flex_shrink_0().text_color(gpui_component::ActiveTheme::theme(${themeArg}).foreground)`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none", hoverable: true })}.into_any_element()`;
}

export function emitMarkdown(node: IrNode, ctx: EmitViewContext): string {
  const explicitId = readString(node.props, "id", node.tag);
  const idExpr = allocElementIdExpr("md", explicitId, ctx, node.debug?.uid);
  let sourceExpr: string;
  const items = node.props.items;
  if (node.props.source) {
    sourceExpr = emitSharedStringExpr(node.props.source, ctx);
  } else if (items?.kind === "state") {
    const itemsInfo = resolveUiStateField(
      items.path,
      ctx,
      items.source,
      items.index_var,
      items.key_expr,
    );
    sourceExpr = ctx.tooltipCaptures
      ? emitOwnedStringExpr(items, ctx)
      : itemsInfo?.fieldKind === "string" || itemsInfo?.fieldKind === "text_editor"
        ? emitSharedStringExpr(items, ctx)
        : `${emitStatePathExpr(items.path, ctx, items.source, items.index_var, items.key_expr)}.clone()`;
  } else if (node.props.content) {
    sourceExpr = emitSharedStringExpr(node.props.content, ctx);
  } else {
    sourceExpr = "gpui::SharedString::new_static(\"\")";
  }

  const size = readNumber(node.props, "size", node.tag);
  let viewExpr =
    size !== undefined
      ? `draki_gpui_core::render_markdown_with_size(${idExpr}, ${sourceExpr}, ${formatFloat(size)})`
      : `draki_gpui_core::render_markdown(${idExpr}, ${sourceExpr})`;
  const selectable = readBool(node.props, "selectable", node.tag);
  if (selectable !== undefined) {
    viewExpr += `.selectable(${selectable})`;
  }
  const onLinkClick = node.props.on_link_click;
  if (onLinkClick) {
    if (isUnitActionValue(onLinkClick)) {
      const msgExpr = emitAppMessageExpr(onLinkClick, node.tag, "onLinkClick", ctx);
      viewExpr += `.on_link_click({ let __draki_app = cx.entity(); let __draki_msg = ${msgExpr}; move |_url, _ev, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(__draki_msg.clone(), window, cx)); } })`;
    } else {
      const { preLet, msgExpr } = emitPayloadAppMessageBinding(
        onLinkClick,
        node.tag,
        "onLinkClick",
        ctx,
        "__url",
      );
      viewExpr += `.on_link_click({ let __draki_app = cx.entity(); ${preLet}move |url, _ev, window, cx| { let __url = url.to_string(); __draki_app.update(cx, |this, cx| this.dispatch(${msgExpr}, window, cx)); } })`;
    }
  } else {
    viewExpr += ".on_link_click(|_url, _ev, _window, _cx| {})";
  }
  return `${applyGpuiStyles(viewExpr, node, ctx, { axisMode: "none" })}.into_any_element()`;
}

export function emitMouseArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const idExpr = allocElementIdExpr("mouse", undefined, ctx, node.debug?.uid);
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

  if (node.props.on_press || node.props.on_double_click) {
    const preLets: string[] = [];
    const stmts: string[] = ["cx.stop_propagation();"];
    if (node.props.on_press) {
      const msg = emitAppMessageExpr(node.props.on_press, "MouseArea", "onClick", ctx);
      const plan = takeLazyGpuiClosurePlan(msg);
      if (plan) {
        for (const pl of plan.preLets) {
          preLets.push(pl.replace(/__draki_cap_/g, "__draki_press_cap_"));
        }
        const dispatchExpr = plan.lazyMsgExpr.replace(/__draki_cap_/g, "__draki_press_cap_");
        stmts.push(
          `__draki_app.update(cx, |this, cx| this.dispatch(${dispatchExpr}, window, cx));`,
        );
      } else if (isStaticAppMessageExpr(msg)) {
        stmts.push(`__draki_app.update(cx, |this, cx| this.dispatch(${msg}, window, cx));`);
      } else {
        preLets.push(`let __draki_press_msg = ${msg};`);
        stmts.push(
          "__draki_app.update(cx, |this, cx| this.dispatch(__draki_press_msg.clone(), window, cx));",
        );
      }
    }
    if (node.props.on_double_click) {
      const dblMsg = emitAppMessageExpr(
        node.props.on_double_click,
        "MouseArea",
        "onDoubleClick",
        ctx,
      );
      const plan = takeLazyGpuiClosurePlan(dblMsg);
      if (plan) {
        for (const pl of plan.preLets) {
          preLets.push(pl.replace(/__draki_cap_/g, "__draki_dbl_cap_"));
        }
        const dispatchExpr = plan.lazyMsgExpr.replace(/__draki_cap_/g, "__draki_dbl_cap_");
        stmts.push(
          `if ev.click_count >= 2 { __draki_app.update(cx, |this, cx| this.dispatch(${dispatchExpr}, window, cx)); }`,
        );
      } else if (isStaticAppMessageExpr(dblMsg)) {
        stmts.push(
          `if ev.click_count >= 2 { __draki_app.update(cx, |this, cx| this.dispatch(${dblMsg}, window, cx)); }`,
        );
      } else {
        preLets.push(`let __draki_dbl_msg = ${dblMsg};`);
        stmts.push(
          "if ev.click_count >= 2 { __draki_app.update(cx, |this, cx| this.dispatch(__draki_dbl_msg.clone(), window, cx)); }",
        );
      }
    }
    const pre = preLets.length > 0 ? `${preLets.join(" ")} ` : "";
    base += `.on_mouse_down(gpui::MouseButton::Left, { let __draki_app = cx.entity(); ${pre}move |ev: &gpui::MouseDownEvent, window, cx| { ${stmts.join(" ")} } })`;
  }
  if (node.props.on_release) {
    const msg = emitAppMessageExpr(node.props.on_release, "MouseArea", "onRelease", ctx);
    base += `.on_mouse_up(gpui::MouseButton::Left, ${emitGpuiStopMouseDownClosure(msg)})`;
  }
  if (node.props.on_right_press) {
    const msg = emitAppMessageExpr(node.props.on_right_press, "MouseArea", "onRightClick", ctx);
    base += `.on_mouse_down(gpui::MouseButton::Right, ${emitGpuiStopMouseDownClosure(msg)})`;
  }
  if (node.props.on_middle_press) {
    const msg = emitAppMessageExpr(node.props.on_middle_press, "MouseArea", "onMiddleClick", ctx);
    base += `.on_mouse_down(gpui::MouseButton::Middle, ${emitGpuiStopMouseDownClosure(msg)})`;
  }
  if (node.props.on_enter || node.props.on_exit) {
    const preLets: string[] = [];
    let enterArm = "";
    let exitArm = "";
    if (node.props.on_enter) {
      const enterMsg = emitAppMessageExpr(node.props.on_enter, "MouseArea", "onEnter", ctx);
      const plan = takeLazyGpuiClosurePlan(enterMsg);
      if (plan) {
        for (const pl of plan.preLets) {
          preLets.push(pl.replace(/__draki_cap_/g, "__draki_enter_cap_"));
        }
        const dispatchExpr = plan.lazyMsgExpr.replace(/__draki_cap_/g, "__draki_enter_cap_");
        enterArm = `__draki_app.update(cx, |this, cx| this.dispatch(${dispatchExpr}, window, cx));`;
      } else if (isStaticAppMessageExpr(enterMsg)) {
        enterArm = `__draki_app.update(cx, |this, cx| this.dispatch(${enterMsg}, window, cx));`;
      } else {
        preLets.push(`let __draki_enter_msg = ${enterMsg};`);
        enterArm =
          "__draki_app.update(cx, |this, cx| this.dispatch(__draki_enter_msg.clone(), window, cx));";
      }
    }
    if (node.props.on_exit) {
      const exitMsg = emitAppMessageExpr(node.props.on_exit, "MouseArea", "onExit", ctx);
      const plan = takeLazyGpuiClosurePlan(exitMsg);
      if (plan) {
        for (const pl of plan.preLets) {
          preLets.push(pl.replace(/__draki_cap_/g, "__draki_exit_cap_"));
        }
        const dispatchExpr = plan.lazyMsgExpr.replace(/__draki_cap_/g, "__draki_exit_cap_");
        exitArm = `__draki_app.update(cx, |this, cx| this.dispatch(${dispatchExpr}, window, cx));`;
      } else if (isStaticAppMessageExpr(exitMsg)) {
        exitArm = `__draki_app.update(cx, |this, cx| this.dispatch(${exitMsg}, window, cx));`;
      } else {
        preLets.push(`let __draki_exit_msg = ${exitMsg};`);
        exitArm =
          "__draki_app.update(cx, |this, cx| this.dispatch(__draki_exit_msg.clone(), window, cx));";
      }
    }
    const pre = preLets.length > 0 ? `${preLets.join(" ")} ` : "";
    base += `.on_hover({ let __draki_app = cx.entity(); ${pre}move |hovered: &bool, window, cx| { if *hovered { ${enterArm} } else { ${exitArm} } } })`;
  }

  base += `.child(${emitSingleOrColElement(node.children, "MouseArea", ctx, emitNode)})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none", hoverable: true })}.into_any_element()`;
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
      ? maybeOutlineGpuiNode(col.header_node, ctx, emitNode)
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
      loopKeyVars: [...(ctx.loopKeyVars ?? []), undefined],
      inLocalScope: true,
      inlineChainDepth: 0,
    };
    const cells = spec.columns.map((col) => {
      const cellEl = col.cell
        ? maybeOutlineGpuiNode(col.cell, innerCtx, emitNode, OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT)
        : "gpui::div().into_any_element()";
      return `gpui::div().flex_1().px(gpui::px(${formatFloat(padX)})).py(gpui::px(${formatFloat(padY)})).child(${cellEl})`;
    });
    const iter = `${emitStatePathExpr(spec.rows_state, ctx, spec.rows_state_source)}.iter()`;
    rowsExpr = `{ let __draki_iter = (${iter}).enumerate(); let mut __rows: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (${idxVar}, row) in __draki_iter { __rows.push(gpui::div().flex().flex_row().w_full().border_b(gpui::px(1.0_f32)).border_color(if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.06_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.06_f32) })${cells.map((c) => `.child(${c})`).join("")}.into_any_element()); } __rows }`;
  } else {
    const count = spec.static_row_count ?? 0;
    const rows: string[] = [];
    for (let r = 0; r < count; r++) {
      const cells = spec.columns.map((col) => {
        const cellNode = col.static_cells?.[r];
        const cellEl = cellNode
          ? maybeOutlineGpuiNode(cellNode, ctx, emitNode)
          : "gpui::div().into_any_element()";
        return `gpui::div().flex_1().px(gpui::px(${formatFloat(padX)})).py(gpui::px(${formatFloat(padY)})).child(${cellEl})`;
      });
      rows.push(
        `gpui::div().flex().flex_row().w_full()${cells.map((c) => `.child(${c})`).join("")}.into_any_element()`,
      );
    }
    rowsExpr = `vec![${rows.join(", ")}]`;
  }

  const base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().w_full().child(${headerRow}).children(${rowsExpr})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "column", hoverable: true })}.into_any_element()`;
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
    const body = maybeOutlineGpuiNode(pane.body, ctx, emitNode);
    return `.child(gpui_component::resizable_panel().child(${body}))`;
  });

  const base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().size_full().child(${groupFn}${panels.join("")})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none", hoverable: true })}.into_any_element()`;
}

export function emitComboBox(node: IrNode, ctx: EmitViewContext): string {
  return emitSelectControl(node, ctx, true);
}

export function emitQrCode(node: IrNode, ctx: EmitViewContext): string {
  const payload = node.props.data
    ? emitAsStrExpr(node.props.data, ctx)
    : emitAsStrExpr(node.props.value, ctx);
  let qrExpr = `draki_gpui_core::DrakiQrCode::new(${payload}, theme_mode.is_dark())`;
  const cellSize = readNumber(node.props, "cell_size", "QrCode");
  if (cellSize !== undefined) {
    qrExpr += `.cell_size(${formatFloat(cellSize)})`;
  }
  const totalSize = readNumber(node.props, "total_size", "QrCode");
  if (totalSize !== undefined) {
    qrExpr += `.total_size(${formatFloat(totalSize)})`;
  }
  return `${applyGpuiStyles(qrExpr, node, ctx, { axisMode: "none" })}.into_any_element()`;
}
