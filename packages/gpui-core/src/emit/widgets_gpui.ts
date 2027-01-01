import { type IrNode } from "@draki/core";
import { applyGpuiStyles } from "../style_emit.ts";
import { emitAppMessageExpr, emitGpuiClickClosure } from "./actions.ts";
import {
  allocElementIdExpr,
  emitDevToolsDivExpr,
  wrapDevToolsStyleExpr,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import {
  emitBoolExpr,
  emitOwnedStringExpr,
  emitOwnedTextChildren,
} from "./messages.ts";
import { readBool, readString } from "./primitives.ts";
import {
  appendGpuiChildren,
  emitChildElement,
  maybeOutlineGpuiNode,
} from "./widgets_basic.ts";
import { emitInput, emitMarkdown, emitSwitch } from "./widgets_controls.ts";

/** Emits `<GpuiGlass>`: frosted Liquid Glass chrome / sidebar / capsule / sheet surface. */
export function emitGpuiGlass(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const variant = readString(node.props, "variant", "GpuiGlass") ?? "chrome";
  const hasExplicitBg = Boolean(node.props.bg || node.props.gradient);
  const hasExplicitBorder = Boolean(node.props.border_color || node.props.border_width);

  let base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col()`;
  if (!hasExplicitBg) {
    const bgExpr =
      variant === "capsule"
        ? "if theme_mode.is_dark() { draki_gpui_core::rgba_f32(38, 40, 48, 0.72_f32) } else { draki_gpui_core::rgba_f32(255, 255, 255, 0.78_f32) }"
        : variant === "sidebar"
          ? "if theme_mode.is_dark() { draki_gpui_core::rgba_f32(24, 25, 31, 0.76_f32) } else { draki_gpui_core::rgba_f32(246, 247, 250, 0.78_f32) }"
          : variant === "sheet" || variant === "elevated"
            ? "if theme_mode.is_dark() { draki_gpui_core::rgba_f32(30, 32, 38, 0.86_f32) } else { draki_gpui_core::rgba_f32(255, 255, 255, 0.88_f32) }"
            : "if theme_mode.is_dark() { draki_gpui_core::rgba_f32(28, 30, 36, 0.72_f32) } else { draki_gpui_core::rgba_f32(252, 252, 254, 0.76_f32) }";
    base += `.bg(${bgExpr})`;
  }
  if (!hasExplicitBorder) {
    base +=
      ".border(gpui::px(1.0_f32)).border_color(if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.10_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.08_f32) })";
  }

  base += appendGpuiChildren(node.children, "GpuiGlass", ctx, emitNode);
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "container", hoverable: true })}.into_any_element()`;
}

/** Emits `<GpuiSurface>`: semantic content-layer canvas or card surface. */
export function emitGpuiSurface(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const variant = readString(node.props, "variant", "GpuiSurface") ?? "canvas";
  let base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col()`;
  if (!node.props.bg && !node.props.gradient) {
    const bgExpr =
      variant === "elevated"
        ? "if theme_mode.is_dark() { draki_gpui_core::rgb_u8(28, 30, 36) } else { draki_gpui_core::rgb_u8(255, 255, 255) }"
        : variant === "subtle"
          ? "if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.04_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.03_f32) }"
          : "if theme_mode.is_dark() { draki_gpui_core::rgb_u8(20, 21, 26) } else { draki_gpui_core::rgb_u8(255, 255, 255) }";
    base += `.bg(${bgExpr})`;
  }
  base += appendGpuiChildren(node.children, "GpuiSurface", ctx, emitNode);
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "container", hoverable: true })}.into_any_element()`;
}

/** Emits `<GpuiSidebar>`: translucent navigation sidebar with collapsible support. */
export function emitGpuiSidebar(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const side = readString(node.props, "side", "GpuiSidebar") ?? "left";
  const borderMethod = side === "right" ? ".border_l(gpui::px(1.0_f32))" : ".border_r(gpui::px(1.0_f32))";
  let base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().h_full()`;
  if (!node.props.bg) {
    base +=
      ".bg(if theme_mode.is_dark() { draki_gpui_core::rgba_f32(24, 25, 31, 0.78_f32) } else { draki_gpui_core::rgba_f32(246, 247, 250, 0.80_f32) })";
  }
  if (!node.props.border_color && !node.props.border_width) {
    base += `${borderMethod}.border_color(if theme_mode.is_dark() { draki_gpui_core::rgba_f32(255, 255, 255, 0.08_f32) } else { draki_gpui_core::rgba_f32(24, 24, 27, 0.08_f32) })`;
  }
  base += appendGpuiChildren(node.children, "GpuiSidebar", ctx, emitNode);
  const el = `${applyGpuiStyles(base, node, ctx, { axisMode: "column", hoverable: true })}.into_any_element()`;

  if (node.props.collapsed) {
    const collapsedCond = emitBoolExpr(node.props.collapsed, ctx, "collapsed");
    return `if ${collapsedCond} { gpui::div().into_any_element() } else { ${el} }`;
  }
  return el;
}

/** Emits `<GpuiTabBar>`: horizontal segmented / pill tab bar. */
export function emitGpuiTabBar(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_row().items_center()`;
  base += appendGpuiChildren(node.children, "GpuiTabBar", ctx, emitNode);
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "row", hoverable: true })}.into_any_element()`;
}

/** Emits `<GpuiTab>`: interactive tab button with active/hover styling. */
export function emitGpuiTab(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const idExpr = allocElementIdExpr("tab", undefined, ctx, node.debug?.uid);
  const disabledVal = node.props.disabled;
  const disabledExpr = disabledVal ? emitBoolExpr(disabledVal, ctx, "disabled") : undefined;
  const isStaticDisabled = disabledVal?.kind === "boolean" && disabledVal.value === true;

  let base = `gpui::div().id(${idExpr}).flex().flex_row().items_center().justify_center()`;
  if (!isStaticDisabled) {
    base += disabledExpr
      ? `.when(!(${disabledExpr}), |d| d.cursor_pointer())`
      : ".cursor_pointer()";
  }
  if (node.props.label) {
    base += `.child(${emitOwnedStringExpr(node.props.label, ctx)})`;
  } else if (node.children.some((c) => c.kind === "node")) {
    base += appendGpuiChildren(node.children, "GpuiTab", ctx, emitNode);
  } else {
    base += `.child(${emitOwnedTextChildren(node.children, "GpuiTab", ctx)})`;
  }

  const styled = applyGpuiStyles(base, node, ctx, {
    interactive: !isStaticDisabled,
    axisMode: "row",
    disabledExpr,
  });

  const onPress = node.props.on_press;
  if (!onPress || isStaticDisabled) return `${styled}.into_any_element()`;
  const msgExpr = emitAppMessageExpr(onPress, "GpuiTab", "onClick", ctx);
  const clickClosure = emitGpuiClickClosure(msgExpr);
  return disabledExpr
    ? `${styled}.when(!(${disabledExpr}), |d| d.on_click(${clickClosure})).into_any_element()`
    : `${styled}.on_click(${clickClosure}).into_any_element()`;
}

/** Emits `<GpuiResizable>`: native `gpui_component::h_resizable` / `v_resizable` split panel group. */
export function emitGpuiResizable(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const explicitId = readString(node.props, "id", "GpuiResizable");
  const idExpr = allocElementIdExpr("resizable", explicitId, ctx);
  const axis = readString(node.props, "axis", "GpuiResizable") ?? "horizontal";
  const groupFn =
    axis === "vertical"
      ? `gpui_component::v_resizable(${idExpr})`
      : `gpui_component::h_resizable(${idExpr})`;

  const panels = node.children.map((child) => {
    const inner =
      child.kind === "node"
        ? maybeOutlineGpuiNode(child.node, ctx, emitNode)
        : emitChildElement(child, "GpuiResizable", ctx, emitNode);
    return `.child(gpui_component::resizable_panel().child(${inner}))`;
  });

  const base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_col().size_full().child(${groupFn}${panels.join("")})`;
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "none", hoverable: true })}.into_any_element()`;
}

/** Emits `<GpuiButton>`: native `gpui_component::button::Button` when using built-in variants without custom overrides, or rich styled interactive div. */
export function emitGpuiButton(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const explicitId = readString(node.props, "id", "GpuiButton");
  const idExpr = allocElementIdExpr("gbtn", explicitId, ctx, node.debug?.uid);
  const variant = readString(node.props, "variant", "GpuiButton");
  const disabledVal = node.props.disabled;
  const disabledExpr = disabledVal ? emitBoolExpr(disabledVal, ctx, "disabled") : undefined;
  const isStaticDisabled = disabledVal?.kind === "boolean" && disabledVal.value === true;

  const hasCustomVisuals = Boolean(
    node.props.bg ||
      node.props.gradient ||
      node.props.border_color ||
      node.props.min_width ||
      node.props.min_height ||
      node.props.flex ||
      node.props.flex_shrink ||
      node.props.truncate ||
      node.dark?.props ||
      node.states?.hovered ||
      (node.data_styles && node.data_styles.length > 0) ||
      (node.dynamic_styles && Object.keys(node.dynamic_styles).length > 0) ||
      (node.dynamic_dark_styles && Object.keys(node.dynamic_dark_styles).length > 0) ||
      (node.dynamic_states?.hovered && Object.keys(node.dynamic_states.hovered).length > 0) ||
      variant === "glass" ||
      variant === "subtle",
  );

  if (!hasCustomVisuals && variant && ["primary", "secondary", "ghost", "danger"].includes(variant)) {
    let btn = `gpui_component::button::Button::new(${idExpr}).${variant}()`;
    if (readBool(node.props, "compact", "GpuiButton")) btn += ".compact()";
    if (readBool(node.props, "outline", "GpuiButton")) btn += ".outline()";
    if (disabledExpr) btn += `.disabled(${disabledExpr})`;
    if (node.props.label) {
      btn += `.label(${emitOwnedStringExpr(node.props.label, ctx)})`;
    } else if (node.children.some((c) => c.kind === "node")) {
      btn += appendGpuiChildren(node.children, "GpuiButton", ctx, emitNode);
    } else if (node.children.length > 0) {
      btn += `.label(${emitOwnedTextChildren(node.children, "GpuiButton", ctx)})`;
    }
    if (node.props.on_press && !isStaticDisabled) {
      const msgExpr = emitAppMessageExpr(node.props.on_press, "GpuiButton", "onClick", ctx);
      btn += `.on_click(${emitGpuiClickClosure(msgExpr)})`;
    }
    return `${wrapDevToolsStyleExpr(btn, node, ctx)}.into_any_element()`;
  }

  let base = `gpui::div().id(${idExpr}).flex().flex_row().items_center().justify_center()`;
  if (!isStaticDisabled) {
    base += disabledExpr
      ? `.when(!(${disabledExpr}), |d| d.cursor_pointer())`
      : ".cursor_pointer()";
  }
  if (node.props.label) {
    base += `.child(${emitOwnedStringExpr(node.props.label, ctx)})`;
  } else if (node.children.some((c) => c.kind === "node")) {
    base += appendGpuiChildren(node.children, "GpuiButton", ctx, emitNode);
  } else {
    base += `.child(${emitOwnedTextChildren(node.children, "GpuiButton", ctx)})`;
  }

  const styled = applyGpuiStyles(base, node, ctx, {
    interactive: !isStaticDisabled,
    axisMode: "row",
    disabledExpr,
  });

  if (!node.props.on_press || isStaticDisabled) {
    return `${styled}.into_any_element()`;
  }
  const msgExpr = emitAppMessageExpr(node.props.on_press, "GpuiButton", "onClick", ctx);
  const clickClosure = emitGpuiClickClosure(msgExpr);
  return disabledExpr
    ? `${styled}.when(!(${disabledExpr}), |d| d.on_click(${clickClosure})).into_any_element()`
    : `${styled}.on_click(${clickClosure}).into_any_element()`;
}

/** Emits `<GpuiBadge>`: pill badge for tags, status indicators, and counts. */
export function emitGpuiBadge(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  let base = `${emitDevToolsDivExpr(node, ctx)}.flex().flex_row().items_center().justify_center()`;
  if (!node.props.radius) base += ".rounded_full()";
  if (node.children.some((c) => c.kind === "node")) {
    base += appendGpuiChildren(node.children, "GpuiBadge", ctx, emitNode);
  } else {
    base += `.child(${emitOwnedTextChildren(node.children, "GpuiBadge", ctx)})`;
  }
  return `${applyGpuiStyles(base, node, ctx, { axisMode: "row", hoverable: true })}.into_any_element()`;
}

export function emitGpuiInput(node: IrNode, ctx: EmitViewContext): string {
  return emitInput(node, ctx);
}

export function emitGpuiSwitch(node: IrNode, ctx: EmitViewContext): string {
  return emitSwitch(node, ctx);
}

export function emitGpuiMarkdown(node: IrNode, ctx: EmitViewContext): string {
  return emitMarkdown(node, ctx);
}
