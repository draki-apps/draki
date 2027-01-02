import { isImageRef, registerImageFromPath } from "../images.ts";
import { isLottieRef, localLottie } from "../lottie/bake.ts";
import { DARK_VISUAL_PROP_NAMES, DATA_VARIANT_PROP_NAMES } from "../style/style_types.ts";
import { extractBinding } from "../proxy.ts";
import {
  StaticEvalError,
  type InteractionState,
  type IrExpr,
  type IrNode,
  type IrValue,
  type StateSource,
} from "../types.ts";
import {
  describeInvalidValue,
  isRawComponentNode,
  isRawFragment,
  isRawHNode,
} from "./source_guard.ts";

export interface ValidationContext {
  allowSlot: boolean;
  allowedSlots: Set<string>;
  seenSlots: Map<string, number>;
  loopDepth?: number;
}

export type ChildNodeValidator = (raw: unknown, ctx: ValidationContext) => IrNode;

export const PROP_ALIASES: Record<string, string> = {
  onClick: "on_press",
  onPress: "on_press",
  onRelease: "on_release",
  onDoubleClick: "on_double_click",
  onRightClick: "on_right_press",
  onRightPress: "on_right_press",
  onMiddleClick: "on_middle_press",
  onMiddlePress: "on_middle_press",
  onEnter: "on_enter",
  onExit: "on_exit",
  onChange: "on_change",
  onInput: "on_change",
  onQueryChange: "on_query_change",
  onToggle: "on_toggle",
  onSelect: "on_select",
  onSubmit: "on_submit",
  onFocus: "on_focus",
  onBlur: "on_blur",
  onAction: "on_action",
  onLinkClick: "on_link_click",
  onPointClick: "on_point_click",
  onSliceClick: "on_point_click",
  onResize: "on_resize",
  onDrag: "on_drag",
  onScroll: "on_scroll",
  scrollToIndex: "scroll_to_index",
  paddingX: "padding_x",
  paddingY: "padding_y",
  separatorX: "separator_x",
  separatorY: "separator_y",
  translateX: "translate_x",
  translateY: "translate_y",
  contentFit: "content_fit",
  filePath: "file_path",
  cellSize: "cell_size",
  totalSize: "total_size",
  initialValue: "initial_value",
  highlightTheme: "highlight_theme",
  syncPreview: "sync_preview",
  dirtyFlag: "dirty_flag",
  windowControlArea: "window_control_area",
  windowDrag: "window_drag",
};

export const DARK_VISUAL_PROPS: ReadonlySet<string> = new Set(DARK_VISUAL_PROP_NAMES);

export const DATA_VARIANT_PROPS: ReadonlySet<string> = new Set(DATA_VARIANT_PROP_NAMES);

export const REMOVED_STATE_STYLE_PROPS = new Set(["hover", "active", "disabledStyle"]);

export const REMOVED_FLAT_STYLE_ALIASES = new Set([
  "textColor",
  "textSize",
  "textOverflow",
  "borderColor",
  "borderWidth",
  "borderLeft",
  "borderRight",
  "borderTop",
  "borderBottom",
  "minWidth",
  "minHeight",
  "maxWidth",
  "maxHeight",
  "flexShrink",
  "lineHeight",
  "fontWeight",
  "font",
  "fontFamily",
  "fontStyle",
  "alignX",
  "alignY",
]);

export function stateBindingToIr(binding: {
  path: string[];
  source?: StateSource;
  index_var?: string;
  key_expr?: IrExpr;
}): Extract<IrExpr, { kind: "state" }> {
  return {
    kind: "state",
    path: binding.path,
    ...(binding.source ? { source: binding.source } : {}),
    ...(binding.index_var ? { index_var: binding.index_var } : {}),
    ...(binding.key_expr ? { key_expr: binding.key_expr } : {}),
  };
}

export function lowerEventHandler(tag: string, rawKey: string, value: unknown): IrValue {
  const binding = extractBinding(value);
  if (
    binding?.kind === "router_action" ||
    binding?.kind === "theme_action" ||
    binding?.kind === "route_action" ||
    binding?.kind === "local_action" ||
    binding?.kind === "local_setter" ||
    binding?.kind === "local_widget_action" ||
    binding?.kind === "contract_action" ||
    binding?.kind === "combined_action"
  ) {
    return binding;
  }
  throw new StaticEvalError(
    `Non-statically-evaluable value in <${tag} ${rawKey}={...}>: found ${describeInvalidValue(value)}. ` +
      `Event handlers must bind to a contract action (actions.*), useUiState() setter/action, router/route action (useRoute()), or theme action.`,
    { tag, prop: rawKey },
  );
}

export function lowerBoolOrBinding(tag: string, rawKey: string, value: unknown): IrValue {
  if (typeof value === "boolean") return { kind: "boolean", value };
  const binding = extractBinding(value);
  if (binding?.kind === "state") {
    if (binding.path.length === 0) {
      throw new StaticEvalError(
        `Cannot pass root "state" proxy directly to <${tag} ${rawKey}={...}>; access a concrete field.`,
        { tag, prop: rawKey },
      );
    }
    return stateBindingToIr(binding);
  }
  if (binding?.kind === "loop_item") {
    return { kind: "loop_item", var_name: binding.varName, path: binding.path };
  }
  if (binding?.kind === "expr") {
    return { kind: "expr", expr: binding.expr };
  }
  if (
    binding?.kind === "route_is" ||
    binding?.kind === "route_starts_with" ||
    binding?.kind === "route_query_has" ||
    binding?.kind === "route_can_go_back" ||
    binding?.kind === "route_can_go_forward" ||
    binding?.kind === "route_is_loading" ||
    binding?.kind === "route_has_error" ||
    binding?.kind === "theme_is_dark" ||
    binding?.kind === "theme_is_light" ||
    binding?.kind === "theme_is_system"
  ) {
    return binding;
  }
  throw new StaticEvalError(
    `<${tag} ${rawKey}={...}> must receive a symbolic state/route/theme boolean or boolean literal, got ${describeInvalidValue(value)}.`,
    { tag, prop: rawKey },
  );
}

export function lowerContentProp(
  tag: string,
  rawKey: string,
  value: unknown,
  ctx: ValidationContext,
  validateNode: ChildNodeValidator,
): IrValue {
  if (tag === "Tooltip") {
    if (isRawHNode(value) || isRawComponentNode(value) || isRawFragment(value)) {
      return { kind: "node", node: validateNode(value, ctx) };
    }
    if (typeof value === "string") return { kind: "string", value };
    const binding = extractBinding(value);
    if (binding?.kind === "state" && binding.path.length > 0) {
      return stateBindingToIr(binding);
    }
    if (binding?.kind === "loop_item") {
      return { kind: "loop_item", var_name: binding.varName, path: binding.path };
    }
    if (binding?.kind === "expr") {
      return { kind: "expr", expr: binding.expr };
    }
    throw new StaticEvalError(
      `<Tooltip content={...}> must receive a string, state binding, or widget node, got ${describeInvalidValue(value)}.`,
      { tag, prop: rawKey },
    );
  }
  if (tag === "Markdown") {
    if (typeof value === "string") return { kind: "string", value };
    throw new StaticEvalError(
      `<Markdown content={...}> expects a static Markdown string (or use items={state.md} for Rust state).`,
      { tag, prop: rawKey },
    );
  }
  if (tag === "TextEditor") {
    const binding = extractBinding(value);
    if (binding?.kind === "state" && binding.path.length > 0) {
      return stateBindingToIr(binding);
    }
    throw new StaticEvalError(
      `<TextEditor content={...}> must bind to a Rust state text_editor::Content field (or use initialValue="..." for auto-managed state).`,
      { tag, prop: rawKey },
    );
  }
  if (typeof value !== "string" || value.trim().length === 0) {
    throw new StaticEvalError(
      `Expected non-empty SVG XML string for <${tag} ${rawKey}={...}>.`,
      { tag, prop: rawKey },
    );
  }
  return { kind: "string", value };
}

export function lowerSrcProp(tag: string, rawKey: string, value: unknown): IrValue {
  if (tag === "Lottie") {
    if (isLottieRef(value)) return { kind: "lottie_asset", asset_id: value.assetId };
    if (
      (typeof value === "string" && value.trim().length > 0) ||
      (typeof value === "object" && value !== null && !Array.isArray(value))
    ) {
      const ref = localLottie(
        typeof value === "string" ? value.trim() : (value as Record<string, unknown>),
      );
      return { kind: "lottie_asset", asset_id: ref.assetId };
    }
    throw new StaticEvalError(
      `Expected LottieRef (from localLottie()), .json path, or inline Lottie JSON for <Lottie src={...}>, got ${describeInvalidValue(value)}.`,
      { tag, prop: rawKey },
    );
  }
  if (isImageRef(value)) return { kind: "image_asset", file_name: value.fileName };
  if (typeof value === "string" && value.trim().length > 0) {
    return { kind: "image_asset", file_name: registerImageFromPath(value.trim()).fileName };
  }
  throw new StaticEvalError(
    `Expected ImageRef (from localImage()) or local file path string for <${tag} ${rawKey}={...}>, got ${describeInvalidValue(value)}.`,
    { tag, prop: rawKey },
  );
}
