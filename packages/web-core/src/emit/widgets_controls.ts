import { extname } from "node:path";
import {
  StaticEvalError,
  resolveRegisteredImage,
  toSnakeCase,
  type IrNode,
  type IrValue,
} from "@draki/core";
import { assertSafeWebHref } from "../primitives.ts";
import { applyWebStyles } from "../style_emit.ts";
import { emitAppMessageExpr, emitWebValueCallback } from "./actions.ts";
import {
  internImageDataUri,
  internSvg,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import { emitIrExpr, statePathExpr } from "./expr.ts";
import {
  emitAsStrExpr,
  emitBoolExpr,
  emitFloatValueExpr,
  emitOwnedStringExpr,
  emitOwnedTextChildren,
} from "./messages.ts";
import {
  escapeRustString,
  formatFloat,
  loopItemExpr,
  readNumber,
  readString,
} from "./primitives.ts";
import { emitSingleOrColNode } from "./widgets_basic.ts";

export function emitInput(node: IrNode, ctx: EmitViewContext): string {
  const valueExpr = emitOwnedStringExpr(node.props.value, ctx);
  const placeholderExpr = emitOwnedStringExpr(node.props.placeholder, ctx);

  let base: string;
  if (node.props.secure) {
    if (node.props.secure.kind === "boolean") {
      base = node.props.secure.value
        ? `draki_web_core::password_input(${valueExpr}, ${placeholderExpr})`
        : `draki_web_core::input(${valueExpr}, ${placeholderExpr})`;
    } else {
      const secCond = emitBoolExpr(node.props.secure, ctx, "secure");
      base = `if ${secCond} { draki_web_core::password_input(${valueExpr}, ${placeholderExpr}) } else { draki_web_core::input(${valueExpr}, ${placeholderExpr}) }`;
    }
  } else {
    base = `draki_web_core::input(${valueExpr}, ${placeholderExpr})`;
  }

  if (node.props.on_change) {
    const cb = emitWebValueCallback(node.props.on_change, "Input", "onChange", ctx, "String");
    base += `.on_input(${cb})`;
  }
  if (node.props.on_submit) {
    base += `.on_submit(${emitAppMessageExpr(node.props.on_submit, "Input", "onSubmit", ctx)})`;
  }

  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) {
    base += `.disabled(${disabledExpr})`;
  }

  return applyWebStyles(base, node, ctx, { interactive: true, disabledExpr });
}

export function emitTextEditor(node: IrNode, ctx: EmitViewContext): string {
  const contentVal = node.props.content;
  const valueExpr = contentVal
    ? emitOwnedStringExpr(contentVal, ctx)
    : escapeRustString(readString(node.props, "initial_value", "TextEditor") ?? "");
  const placeholderExpr = emitOwnedStringExpr(node.props.placeholder, ctx);

  let base = `draki_web_core::text_editor(${valueExpr}, ${placeholderExpr})`;
  const langVal = node.props.highlight ?? node.props.language;
  if (langVal) {
    base += `.language(${emitOwnedStringExpr(langVal, ctx)})`;
  }
  if (node.props.on_action) {
    const cb = emitWebValueCallback(node.props.on_action, "TextEditor", "onAction", ctx, "String");
    base += `.on_input(${cb})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true });
}

export function emitCheckbox(node: IrNode, ctx: EmitViewContext): string {
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : "false";
  const labelExpr = emitOwnedStringExpr(node.props.label, ctx);

  let base = `draki_web_core::checkbox(${checkedExpr}, ${labelExpr})`;
  if (node.props.on_toggle) {
    const cb = emitWebValueCallback(node.props.on_toggle, "Checkbox", "onToggle", ctx, "bool");
    base += `.on_toggle(${cb})`;
  }
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) base += `.disabled(${disabledExpr})`;
  return applyWebStyles(base, node, ctx, { interactive: true, disabledExpr });
}

export function emitSwitch(node: IrNode, ctx: EmitViewContext): string {
  const checkedExpr = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : "false";
  const labelExpr = emitOwnedStringExpr(node.props.label, ctx);

  let base = `draki_web_core::switch(${checkedExpr}, ${labelExpr})`;
  if (node.props.on_toggle) {
    const cb = emitWebValueCallback(node.props.on_toggle, "Switch", "onToggle", ctx, "bool");
    base += `.on_toggle(${cb})`;
  }
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) base += `.disabled(${disabledExpr})`;
  return applyWebStyles(base, node, ctx, { interactive: true, disabledExpr });
}

export function emitSlider(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Slider") ?? 0;
  const max = readNumber(node.props, "max", "Slider") ?? 100;
  const step = readNumber(node.props, "step", "Slider") ?? 1;
  const valExpr = emitFloatValueExpr(node.props.value, ctx);

  let base = `draki_web_core::slider(${formatFloat(min)}, ${formatFloat(max)}, ${formatFloat(step)}, ${valExpr})`;
  const onChange = node.props.on_change;
  if (onChange) {
    let payloadExpr = "__v";
    if (onChange.kind === "local_setter") {
      const decl = ctx.autoMessages?.decls.find((d) => d.id === onChange.field);
      if (decl?.kind === "int") {
        payloadExpr = "__v.round() as i32";
      }
    }
    const cb = emitWebValueCallback(onChange, "Slider", "onChange", ctx, "f32", payloadExpr);
    base += `.on_slide(${cb})`;
  }
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) {
    base += `.disabled(${disabledExpr})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true, disabledExpr });
}

export function emitProgress(node: IrNode, ctx: EmitViewContext): string {
  const min = readNumber(node.props, "min", "Progress") ?? 0;
  const max = readNumber(node.props, "max", "Progress") ?? 100;
  const rawValExpr = emitFloatValueExpr(node.props.value, ctx);
  const valExpr =
    min !== 0 ? `((${rawValExpr}) - ${formatFloat(min)}).max(0.0_f32)` : rawValExpr;
  const maxVal = min !== 0 ? Math.max(0.0001, max - min) : max;
  let base = `draki_web_core::progress(${valExpr}, ${formatFloat(maxVal)})`;
  const girth = readNumber(node.props, "girth", "Progress");
  if (girth !== undefined) {
    base += `.style(draki_web_core::WebStyle::new().height(draki_web_core::WebLength::Px(${formatFloat(girth)})))`;
  }
  return applyWebStyles(base, node, ctx);
}

export function emitStringVecExpr(val: IrValue | undefined, ctx: EmitViewContext): string {
  if (!val) return "Vec::new()";
  if (val.kind === "string_list") {
    return `vec![${val.values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
  }
  if (val.kind === "state") {
    return `${statePathExpr(val.path, ctx, val.source, val.index_var, val.key_expr)}.iter().map(ToString::to_string).collect::<Vec<String>>()`;
  }
  if (val.kind === "loop_item") {
    return `${loopItemExpr(val.var_name, val.path)}.iter().map(ToString::to_string).collect::<Vec<String>>()`;
  }
  if (val.kind === "expr") {
    const code = emitIrExpr(val.expr, ctx);
    return ctx.hoistPool?.isHoistedIdent(code)
      ? `${code}.iter().map(ToString::to_string).collect::<Vec<String>>()`
      : `(${code}).into_iter().map(|v| v.to_string()).collect::<Vec<String>>()`;
  }
  throw new StaticEvalError(`Expected string list or state/expr binding, got "${val.kind}".`);
}

function emitOwnedStringValue(val: IrValue | undefined, ctx: EmitViewContext): string {
  const expr = emitOwnedStringExpr(val, ctx);
  return expr.endsWith(".to_string()") || expr.startsWith("format!") ? expr : `(${expr}).to_string()`;
}

export function emitSelect(node: IrNode, ctx: EmitViewContext): string {
  const optionsExpr = emitStringVecExpr(node.props.options, ctx);
  const selectedExpr = node.props.value
    ? `Some(${emitOwnedStringValue(node.props.value, ctx)})`
    : "None";
  const placeholderExpr = emitOwnedStringExpr(node.props.placeholder, ctx);

  let base = `draki_web_core::select(${optionsExpr}, ${selectedExpr}, ${placeholderExpr})`;
  const handler = node.props.on_change ?? node.props.on_select;
  if (handler) {
    const cb = emitWebValueCallback(handler, "Select", "onChange", ctx, "String");
    base += `.on_select(${cb})`;
  }
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) {
    base += `.disabled(${disabledExpr})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true, disabledExpr });
}

export function emitComboBox(node: IrNode, ctx: EmitViewContext): string {
  const optionsVal = node.props.options ?? node.props.state;
  const optionsExpr = emitStringVecExpr(optionsVal, ctx);
  const selectedExpr = node.props.value
    ? `Some(${emitOwnedStringValue(node.props.value, ctx)})`
    : "None";
  const placeholderExpr = emitOwnedStringExpr(node.props.placeholder, ctx);

  let base = `draki_web_core::combo_box(${optionsExpr}, ${selectedExpr}, ${placeholderExpr})`;
  const handler = node.props.on_select ?? node.props.on_change;
  if (handler) {
    const cb = emitWebValueCallback(handler, "ComboBox", "onSelect", ctx, "String");
    base += `.on_select(${cb})`;
  }
  if (node.props.on_query_change) {
    const cb = emitWebValueCallback(
      node.props.on_query_change,
      "ComboBox",
      "onQueryChange",
      ctx,
      "String",
    );
    base += `.on_input(${cb})`;
  }
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) {
    base += `.disabled(${disabledExpr})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true, disabledExpr });
}

export function emitRadio(node: IrNode, ctx: EmitViewContext): string {
  const groupName =
    node.props.selected?.kind === "state"
      ? `radio_${node.props.selected.path.join("_")}`
      : "draki_radio";
  const valueExpr = emitOwnedStringExpr(node.props.value, ctx);
  const labelExpr = emitOwnedStringExpr(node.props.label, ctx);
  const checkedCond = node.props.checked
    ? emitBoolExpr(node.props.checked, ctx, "checked")
    : node.props.selected
      ? `(${emitAsStrExpr(node.props.selected, ctx)}) == (${emitAsStrExpr(node.props.value, ctx)})`
      : "false";

  let base = `draki_web_core::radio(${escapeRustString(groupName)}, ${valueExpr}, ${checkedCond}, ${labelExpr})`;
  const handler = node.props.on_select ?? node.props.on_change;
  if (handler) {
    const cb = emitWebValueCallback(handler, "Radio", "onSelect", ctx, "String");
    base += `.on_select(${cb})`;
  }
  const disabledExpr = node.props.disabled
    ? emitBoolExpr(node.props.disabled, ctx, "disabled")
    : undefined;
  if (disabledExpr) {
    base += `.disabled(${disabledExpr})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true, disabledExpr });
}

function extractNodeHeaderTextExpr(headerNode: IrNode, ctx: EmitViewContext): string {
  if (headerNode.tag === "Text" || headerNode.tag === "Span") {
    const owned = emitOwnedTextChildren(headerNode.children, headerNode.tag, ctx);
    return owned.endsWith(".to_string()") || owned.startsWith("format!") || owned === "String::new()"
      ? owned
      : `(${owned}).to_string()`;
  }
  const textChild = headerNode.children.find((c) => c.kind === "text");
  if (textChild && textChild.kind === "text") {
    return `${escapeRustString(textChild.value)}.to_string()`;
  }
  return "String::new()";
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

  const headerExprs = spec.columns.map((col) =>
    col.header_node
      ? extractNodeHeaderTextExpr(col.header_node, ctx)
      : `${escapeRustString(col.header_text ?? "")}.to_string()`,
  );

  let rowsExpr: string;
  if (spec.rows_state) {
    const depth = ctx.loopIndexVars?.length ?? 0;
    const idxVar = depth === 0 ? "index" : `index_${depth}`;
    const nextOwnedByVar = new Map(ctx.loopItemOwnedByVar ?? []);
    nextOwnedByVar.set("row", false);
    const innerCtx: EmitViewContext = {
      ...ctx,
      loopIndexVars: [...(ctx.loopIndexVars ?? []), idxVar],
      loopItemOwned: false,
      loopItemLocalBorrow: false,
      loopItemOwnedByVar: nextOwnedByVar,
    };
    const cellExprs = spec.columns.map((col) =>
      col.cell ? emitNode(col.cell, innerCtx) : "draki_web_core::empty()",
    );
    const rowsRoot = toSnakeCase(spec.rows_state[0] ?? "");
    const rowsSource =
      spec.rows_state_source ??
      (spec.rows_state.length === 1 &&
      ctx.autoMessages?.decls.some((d) => toSnakeCase(d.id) === rowsRoot)
        ? "ui"
        : ctx.dataReceiver
          ? "data"
          : undefined);
    const iter = `${statePathExpr(spec.rows_state, ctx, rowsSource)}.iter()`;
    rowsExpr = `{ let mut __rows: Vec<Vec<draki_web_core::WebNode<AppMessage>>> = Vec::new(); #[allow(unused_variables)] for (${idxVar}, row) in (${iter}).enumerate() { __rows.push(vec![${cellExprs.join(", ")}]); } __rows }`;
  } else {
    const count = spec.static_row_count ?? 0;
    const rows: string[] = [];
    for (let r = 0; r < count; r++) {
      const cellExprs = spec.columns.map((col) => {
        const cellNode = col.static_cells?.[r];
        return cellNode ? emitNode(cellNode, ctx) : "draki_web_core::empty()";
      });
      rows.push(`vec![${cellExprs.join(", ")}]`);
    }
    rowsExpr = `vec![${rows.join(", ")}]`;
  }

  const base = `draki_web_core::table(vec![${headerExprs.join(", ")}], ${rowsExpr})`;
  return applyWebStyles(base, node, ctx);
}

export function emitTooltip(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const child = emitSingleOrColNode(node.children, "Tooltip", ctx, emitNode);
  const content = node.props.content;
  const pos = readString(node.props, "position", "Tooltip");
  const delay = readNumber(node.props, "delay", "Tooltip");

  let base: string;
  if (content?.kind === "node") {
    base = `draki_web_core::tooltip_node(${child}, ${emitNode(content.node, ctx)})`;
    if (pos !== undefined) {
      base += `.tooltip_position(${escapeRustString(pos)})`;
    }
    if (delay !== undefined) {
      base += `.tooltip_delay_ms(${Math.max(0, Math.round(delay))}u32)`;
    }
  } else if (pos !== undefined || delay !== undefined) {
    const tipExpr = emitOwnedStringExpr(content, ctx);
    base = `draki_web_core::tooltip_node(${child}, draki_web_core::text(${tipExpr}))`;
    if (pos !== undefined) {
      base += `.tooltip_position(${escapeRustString(pos)})`;
    }
    if (delay !== undefined) {
      base += `.tooltip_delay_ms(${Math.max(0, Math.round(delay))}u32)`;
    }
  } else {
    const tipExpr = emitOwnedStringExpr(content, ctx);
    base = `draki_web_core::tooltip(${child}, ${tipExpr})`;
  }
  return applyWebStyles(base, node, ctx);
}

export function emitMarkdown(node: IrNode, ctx: EmitViewContext): string {
  let sourceExpr: string;
  if (node.props.source) {
    sourceExpr = emitAsStrExpr(node.props.source, ctx);
  } else if (node.props.items?.kind === "state") {
    sourceExpr = `AsRef::<str>::as_ref(&${statePathExpr(node.props.items.path, ctx, node.props.items.source, node.props.items.index_var, node.props.items.key_expr)})`;
  } else if (node.props.content?.kind === "string") {
    sourceExpr = escapeRustString(node.props.content.value);
  } else {
    sourceExpr = `""`;
  }

  let base = `draki_web_core::markdown(${sourceExpr})`;
  let styleNode = node;
  if (node.dynamic_styles?.size) {
    const sizeExpr = emitFloatValueExpr(node.dynamic_styles.size, ctx);
    const wrapped = /\bas\b/.test(sizeExpr) ? `(${sizeExpr})` : sizeExpr;
    base += `.markdown_size(${wrapped}.max(1.0_f32))`;
    const { size: _consumedDynSize, ...restDyn } = node.dynamic_styles;
    const { size: _consumedPropSize, ...restProps } = node.props;
    styleNode = {
      ...node,
      props: restProps,
      ...(Object.keys(restDyn).length > 0 ? { dynamic_styles: restDyn } : { dynamic_styles: undefined }),
    };
  } else if (node.props.size) {
    const sizeExpr = emitFloatValueExpr(node.props.size, ctx);
    base += `.markdown_size(${sizeExpr})`;
    const { size: _consumedPropSize, ...restProps } = node.props;
    styleNode = { ...node, props: restProps };
  }
  if (node.props.on_link_click) {
    const cb = emitWebValueCallback(
      node.props.on_link_click,
      "Markdown",
      "onLinkClick",
      ctx,
      "String",
    );
    base += `.on_link_click(${cb})`;
  }
  return applyWebStyles(base, styleNode, ctx);
}

export function emitMouseArea(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
): string {
  const child = emitSingleOrColNode(node.children, "MouseArea", ctx, emitNode);
  let base = `draki_web_core::mouse_area(${child})`;
  if (node.props.on_press) {
    base += `.on_click(${emitAppMessageExpr(node.props.on_press, "MouseArea", "onClick", ctx)})`;
  }
  if (node.props.on_enter) {
    base += `.on_mouse_enter(${emitAppMessageExpr(node.props.on_enter, "MouseArea", "onEnter", ctx)})`;
  }
  if (node.props.on_exit) {
    base += `.on_mouse_leave(${emitAppMessageExpr(node.props.on_exit, "MouseArea", "onExit", ctx)})`;
  }
  return applyWebStyles(base, node, ctx, { interactive: true });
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
  const panes = spec.panes.map((pane) => {
    const body = emitNode(pane.body, ctx);
    if (!pane.title) return body;
    return `draki_web_core::web_html("section", vec![draki_web_core::web_html("header", vec![draki_web_core::text(${escapeRustString(pane.title)})]).style(draki_web_core::WebStyle::new().font_weight(600u16)), ${body}]).style(draki_web_core::WebStyle::new().display("flex").flex_direction("column"))`;
  });
  const base = `draki_web_core::pane_grid_axis(vec![${panes.join(", ")}], ${axis === "horizontal" ? "true" : "false"})`;
  return applyWebStyles(base, node, ctx);
}

export function emitQrCode(node: IrNode, ctx: EmitViewContext): string {
  const payload = node.props.data
    ? emitOwnedStringExpr(node.props.data, ctx)
    : emitOwnedStringExpr(node.props.value, ctx);
  const cellSize = readNumber(node.props, "cell_size", "QrCode");
  const totalSize = readNumber(node.props, "total_size", "QrCode");
  const base =
    cellSize !== undefined || totalSize !== undefined
      ? `draki_web_core::qr_code_with_size(${payload}, ${cellSize !== undefined ? `Some(${formatFloat(cellSize)})` : "None"}, ${totalSize !== undefined ? `Some(${formatFloat(totalSize)})` : "None"})`
      : `draki_web_core::qr_code(${payload})`;
  return applyWebStyles(base, node, ctx);
}

const SAFE_IMAGE_MIME_BY_EXT: Record<string, string> = {
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".gif": "image/gif",
  ".webp": "image/webp",
  ".avif": "image/avif",
};

const SAFE_DATA_IMAGE_URI_RE = /^data:image\/(png|jpeg|gif|webp|avif);base64,[A-Za-z0-9+/=]+$/i;

function resolveSafeImageMime(fileName: string): string {
  const ext = extname(fileName).toLowerCase();
  const mime = SAFE_IMAGE_MIME_BY_EXT[ext];
  if (!mime) {
    throw new StaticEvalError(
      `<Image> local asset "${fileName}" has unsupported or disallowed image MIME extension "${ext || "(none)"}"; only PNG, JPEG, GIF, WebP, and AVIF are supported for embedded Web <Image> (use <Svg> for SVG graphics).`,
      { tag: "Image", prop: "src" },
    );
  }
  return mime;
}

function assertSafeStaticImageSrc(rawSrc: string): string {
  const normalized = rawSrc.replace(/[\u0000-\u001f\u007f]+/g, "").trim();
  if (normalized.length === 0) {
    throw new StaticEvalError(`<Image src={...}> must be a non-empty URL.`, {
      tag: "Image",
      prop: "src",
    });
  }
  if (/^data:/i.test(normalized)) {
    const commaIdx = normalized.indexOf(",");
    if (commaIdx < 0) {
      throw new StaticEvalError(
        `<Image src={...}> data URI must use an allowed raster MIME type (image/png, image/jpeg, image/gif, image/webp, or image/avif) with base64 encoding.`,
        { tag: "Image", prop: "src" },
      );
    }
    const compacted = `${normalized.slice(0, commaIdx + 1)}${normalized.slice(commaIdx + 1).replace(/\s+/g, "")}`;
    if (!SAFE_DATA_IMAGE_URI_RE.test(compacted)) {
      throw new StaticEvalError(
        `<Image src={...}> data URI must use an allowed raster MIME type (image/png, image/jpeg, image/gif, image/webp, or image/avif) with base64 encoding.`,
        { tag: "Image", prop: "src" },
      );
    }
    return compacted;
  }
  assertSafeWebHref(rawSrc, "Image", "src");
  return rawSrc;
}

export function emitImage(node: IrNode, ctx: EmitViewContext): string {
  const filePath = node.props.file_path;
  const src = node.props.src;
  const handle = node.props.handle;
  let srcExpr: string;
  let altExpr = `""`;

  if (filePath) {
    srcExpr = emitOwnedStringExpr(filePath, ctx);
  } else if (src?.kind === "image_asset") {
    const mime = resolveSafeImageMime(src.file_name);
    const asset = resolveRegisteredImage(src.file_name);
    if (asset) {
      const b64 = Buffer.from(asset.bytes).toString("base64");
      const dataUri = `data:${mime};base64,${b64}`;
      srcExpr = internImageDataUri(dataUri, ctx);
    } else {
      srcExpr = escapeRustString(`images/${src.file_name}`);
    }
    altExpr = escapeRustString(src.file_name);
  } else if (src?.kind === "string") {
    const safeSrc = assertSafeStaticImageSrc(src.value);
    srcExpr = escapeRustString(safeSrc);
  } else if (handle?.kind === "state" || handle?.kind === "loop_item") {
    srcExpr = emitOwnedStringExpr(handle, ctx);
  } else {
    throw new StaticEvalError(
      `<Image> requires src="...", filePath="...", or handle={state.img}.`,
    );
  }

  let base = `draki_web_core::image(${srcExpr}, ${altExpr})`;
  const fit = readString(node.props, "content_fit", "Image");
  if (fit) {
    base += `.style(draki_web_core::WebStyle::new().custom_prop("object-fit", ${escapeRustString(fit)}))`;
  }
  return applyWebStyles(base, node, ctx);
}

export function emitSvg(node: IrNode, ctx: EmitViewContext): string {
  const xml = readString(node.props, "content", "Svg");
  if (!xml) throw new StaticEvalError(`<Svg> requires static "content" SVG XML string.`);
  const markupExpr = internSvg(xml, ctx);
  return applyWebStyles(`draki_web_core::svg(${markupExpr})`, node, ctx);
}
