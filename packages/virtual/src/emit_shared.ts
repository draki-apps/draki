import {
  StaticEvalError,
  type EngineEmitHelpers,
  type IrNode,
  type IrValue,
} from "@draki/core";
import {
  VIRTUAL_PLUGIN_NAME,
  VIRTUAL_SPEC_PLUGIN,
  type VirtualSpecData,
  type VirtualSpecType,
} from "./primitives.ts";

const MAX_WASM32_USIZE = 0xffff_ffff;

const RUST_2024_KEYWORDS = new Set([
  "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
  "extern", "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod",
  "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
  "true", "type", "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final",
  "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
]);

export function formatRustFloat(n: number): string {
  if (Number.isNaN(n)) return "f32::NAN";
  if (n === Infinity) return "f32::INFINITY";
  if (n === -Infinity) return "f32::NEG_INFINITY";
  if (Object.is(n, -0)) return "0.0_f32";
  if (!Number.isFinite(Math.fround(n))) {
    return n > 0 ? "f32::INFINITY" : "f32::NEG_INFINITY";
  }
  const s = String(n);
  if (s.includes(".") || s.includes("e") || s.includes("E")) {
    return `${s}_f32`;
  }
  return `${s}.0_f32`;
}

export function formatRustUsize(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return "0";
  const rounded = Math.round(n);
  if (rounded >= MAX_WASM32_USIZE) return `${MAX_WASM32_USIZE}`;
  return `${rounded}`;
}

export function assertIdent(name: string, label = "identifier"): string {
  if (name === "_" || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) {
    throw new StaticEvalError(`Invalid Rust ${label} "${name}".`);
  }
  if (RUST_2024_KEYWORDS.has(name)) {
    throw new StaticEvalError(
      `Invalid Rust ${label} "${name}": "${name}" is a reserved Rust 2024 keyword.`,
    );
  }
  return name;
}

export function escapeRustString(str: string): string {
  let out = '"';
  for (let i = 0; i < str.length; i++) {
    const ch = str[i]!;
    switch (ch) {
      case "\\":
        out += "\\\\";
        continue;
      case '"':
        out += '\\"';
        continue;
      case "\n":
        out += "\\n";
        continue;
      case "\r":
        out += "\\r";
        continue;
      case "\t":
        out += "\\t";
        continue;
      case "\0":
        out += "\\0";
        continue;
    }

    const code = str.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      out += `\\u{${code.toString(16).padStart(2, "0")}}`;
    } else if (code >= 0xd800 && code <= 0xdbff) {
      const next = i + 1 < str.length ? str.charCodeAt(i + 1) : 0;
      if (next >= 0xdc00 && next <= 0xdfff) {
        out += ch + str[i + 1]!;
        i++;
      } else {
        out += "\\u{fffd}";
      }
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      out += "\\u{fffd}";
    } else if (
      (code >= 0x202a && code <= 0x202e) ||
      (code >= 0x2066 && code <= 0x2069)
    ) {
      out += `\\u{${code.toString(16).padStart(4, "0")}}`;
    } else {
      out += ch;
    }
  }
  return `${out}"`;
}

export function readVirtualSpec(
  node: IrNode,
  expectedType: VirtualSpecType,
): VirtualSpecData {
  const val = node.props.virtual_spec;
  if (
    !val ||
    val.kind !== "plugin_data" ||
    (val.plugin !== VIRTUAL_SPEC_PLUGIN && val.plugin !== VIRTUAL_PLUGIN_NAME) ||
    val.type !== expectedType
  ) {
    throw new StaticEvalError(
      `<${node.tag}> expected plugin_data "${expectedType}" in prop "virtual_spec".`,
      { tag: node.tag, prop: "virtual_spec" },
    );
  }
  return val.data as VirtualSpecData;
}

export interface VirtualLoopBody {
  readonly bodyNode: IrNode;
  readonly itemVar: string;
  readonly indexVar: string;
}

export function extractVirtualLoopBody(node: IrNode): VirtualLoopBody {
  const firstChild = node.children[0];
  if (!firstChild || firstChild.kind !== "node") {
    throw new StaticEvalError(
      `<${node.tag}> requires a <For> child node defining the virtualized item template.`,
      { tag: node.tag },
    );
  }
  if (firstChild.node.tag === "For") {
    const forNode = firstChild.node;
    const bodyChild = forNode.children[0];
    if (!bodyChild || bodyChild.kind !== "node") {
      throw new StaticEvalError(
        `<${node.tag}> <For> child is missing its item template widget node.`,
        { tag: node.tag },
      );
    }
    const itemVar =
      forNode.props.item_var?.kind === "string"
        ? assertIdent(forNode.props.item_var.value, "loop item variable")
        : "item";
    const indexVar =
      forNode.props.index_var?.kind === "string"
        ? assertIdent(forNode.props.index_var.value, "loop index variable")
        : "index";
    return { bodyNode: bodyChild.node, itemVar, indexVar };
  }
  return { bodyNode: firstChild.node, itemVar: "item", indexVar: "index" };
}

export function emitVirtualLoopBodyExpr(
  body: VirtualLoopBody,
  helpers: EngineEmitHelpers,
): string {
  if (helpers.emitLoopChild) {
    return helpers.emitLoopChild(body.bodyNode, {
      indexVar: body.indexVar,
      itemVar: body.itemVar,
      itemOwned: false,
      itemLocalBorrow: true,
    });
  }
  return helpers.emitChild(body.bodyNode);
}

export function emitVirtualItemsSlice(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string {
  const val = node.props.items;
  if (!val) {
    throw new StaticEvalError(`<${node.tag}> is missing required "items" binding.`, {
      tag: node.tag,
      prop: "items",
    });
  }
  if (helpers.emitItemsSliceExpr) {
    return helpers.emitItemsSliceExpr(val);
  }
  if (val.kind === "state") {
    const expr = helpers.emitExpr({
      kind: "state",
      path: val.path,
      ...(val.source ? { source: val.source } : {}),
      ...(val.index_var ? { index_var: val.index_var } : {}),
    });
    return `&${expr}`;
  }
  if (val.kind === "loop_item") {
    const expr = helpers.emitExpr({
      kind: "loop_item",
      var_name: val.var_name,
      path: val.path,
    });
    return `&${expr}`;
  }
  if (val.kind === "expr") {
    const expr = helpers.emitExpr(val.expr);
    return `&(${expr})`;
  }
  if (val.kind === "string_list") {
    const items = val.values.map((s) => escapeRustString(s)).join(", ");
    return `&[${items}]`;
  }
  throw new StaticEvalError(
    `<${node.tag} items={...}> expected symbolic list state, loop item, or list expression, got "${val.kind}".`,
    { tag: node.tag, prop: "items" },
  );
}

export function emitScrollOffsetExpr(
  val: IrValue | undefined,
  helpers: EngineEmitHelpers,
): string {
  if (helpers.emitFloatExpr) {
    return helpers.emitFloatExpr(val, "0.0_f32");
  }
  if (!val) return "0.0_f32";
  if (val.kind === "number") return formatRustFloat(val.value);
  if (val.kind === "state") {
    const raw = helpers.emitExpr({
      kind: "state",
      path: val.path,
      ...(val.source ? { source: val.source } : {}),
      ...(val.index_var ? { index_var: val.index_var } : {}),
    });
    if (val.path.length === 1) {
      const decl = helpers.getLocalSetterDecl(val.path[0]!);
      if (decl?.kind === "float") return raw;
    }
    return `(${raw}) as f32`;
  }
  if (val.kind === "expr") {
    return `(${helpers.emitExpr(val.expr)}) as f32`;
  }
  if (val.kind === "loop_item") {
    const raw = helpers.emitExpr({
      kind: "loop_item",
      var_name: val.var_name,
      path: val.path,
    });
    return `(${raw}) as f32`;
  }
  if (val.kind === "loop_index") {
    return `(${assertIdent(val.var_name, "loop index")}) as f32`;
  }
  return "0.0_f32";
}

export function emitMeasuredSizesCloneExpr(
  val: IrValue,
  helpers: EngineEmitHelpers,
): string {
  if (val.kind === "state") {
    const raw = helpers.emitExpr({
      kind: "state",
      path: val.path,
      ...(val.source ? { source: val.source } : {}),
      ...(val.index_var ? { index_var: val.index_var } : {}),
    });
    return `${raw}.clone()`;
  }
  if (val.kind === "loop_item") {
    const raw = helpers.emitExpr({
      kind: "loop_item",
      var_name: val.var_name,
      path: val.path,
    });
    return `${raw}.clone()`;
  }
  if (val.kind === "expr") {
    return `(${helpers.emitExpr(val.expr)}).clone()`;
  }
  throw new StaticEvalError(
    `Expected symbolic state, loop item, or expression for measured_sizes, got "${val.kind}".`,
  );
}

export function emitVirtualWindowConfig(
  spec: VirtualSpecData,
  scrollOffsetVal: IrValue | undefined,
  helpers: EngineEmitHelpers,
  viewportSizeVal?: IrValue,
  measuredSizesVal?: IrValue,
): string {
  let cfg = `draki_plugin_virtual::VirtualWindowConfig::new(0, ${formatRustFloat(spec.estimateSize)})`;
  const viewportExpr = viewportSizeVal
    ? emitScrollOffsetExpr(viewportSizeVal, helpers)
    : formatRustFloat(spec.viewportSize);
  cfg += `.with_viewport_size(${viewportExpr})`;
  cfg += `.with_scroll_offset(${emitScrollOffsetExpr(scrollOffsetVal, helpers)})`;
  cfg += `.with_overscan(${formatRustUsize(spec.overscan)})`;
  if (spec.gap > 0) {
    cfg += `.with_gap(${formatRustFloat(spec.gap)})`;
  }
  if (spec.paddingStart > 0 || spec.paddingEnd > 0) {
    cfg += `.with_padding(${formatRustFloat(spec.paddingStart)}, ${formatRustFloat(spec.paddingEnd)})`;
  }
  if (spec.lanes > 1) {
    cfg += `.with_lanes(${formatRustUsize(spec.lanes)})`;
  }
  if (spec.horizontal) {
    cfg += ".with_horizontal(true)";
  }
  if (spec.stickyIndices.length > 0) {
    cfg += `.with_sticky_indices(vec![${spec.stickyIndices.map(formatRustUsize).join(", ")}])`;
  }
  if (measuredSizesVal) {
    cfg += `.with_measured_sizes(${emitMeasuredSizesCloneExpr(measuredSizesVal, helpers)})`;
  } else if (spec.measuredSizes) {
    const entries = Object.entries(spec.measuredSizes).sort(
      ([a], [b]) => Number(a) - Number(b),
    );
    for (const [key, size] of entries) {
      cfg += `.with_measured_size(${formatRustUsize(Number(key))}, ${formatRustFloat(size)})`;
    }
  }
  return cfg;
}

function emitFloatEventCallback(
  node: IrNode,
  propKey: string,
  propName: string,
  eventParam: string,
  helpers: EngineEmitHelpers,
): string {
  const val = node.props[propKey];
  if (!val) {
    throw new StaticEvalError(
      `<${node.tag}> requires an "${propKey}" binding for runtime virtualization.`,
      { tag: node.tag, prop: propName },
    );
  }
  let payloadExpr = eventParam;
  if (val.kind === "local_setter") {
    const decl = helpers.getLocalSetterDecl(val.field);
    if (decl?.kind === "int") {
      payloadExpr = `f32::round(${eventParam}) as i32`;
    }
  }
  return helpers.emitEventCallback({
    val,
    tag: node.tag,
    propName,
    eventParam,
    eventType: "f32",
    payloadExpr,
  });
}

export function emitOnScrollCallback(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string {
  return emitFloatEventCallback(node, "on_scroll", "onScroll", "__scroll_offset", helpers);
}

export function emitOnViewportResizeCallback(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string {
  return emitFloatEventCallback(
    node,
    "on_viewport_resize",
    "onViewportResize",
    "__viewport_size",
    helpers,
  );
}

export function emitOnMeasureItemCallback(
  node: IrNode,
  helpers: EngineEmitHelpers,
  options?: {
    eventParam?: string;
    eventType?: string;
    payloadExpr?: string;
  },
): string | undefined {
  const val = node.props.on_measure_item;
  if (!val) return undefined;
  const eventParam = options?.eventParam ?? "__measurement";
  const eventType = options?.eventType ?? "(usize, f32)";
  const payloadExpr = options?.payloadExpr ?? eventParam;
  return helpers.emitEventCallback({
    val,
    tag: node.tag,
    propName: "onMeasureItem",
    eventParam,
    eventType,
    payloadExpr,
  });
}

export function isNonFillLength(val: IrValue | undefined): boolean {
  return Boolean(val && val.kind === "length" && val.mode !== "fill");
}

export function hasOuterBoxStyle(node: IrNode): boolean {
  const p = node.props;
  return Boolean(
    isNonFillLength(p.width) ||
      isNonFillLength(p.height) ||
      p.max_width ||
      p.max_height ||
      p.padding ||
      p.bg ||
      p.border_color ||
      p.border_width ||
      p.radius,
  );
}
