import type { IrChild, IrExpr, IrNode, IrValue, LocalStateOp } from "./types.ts";

function escapeXml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function toSnakeCase(segment: string): string {
  return segment
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/-/g, "_")
    .toLowerCase();
}

function formatExprBrief(expr: IrExpr): string {
  switch (expr.kind) {
    case "state":
      return formatStatePath(expr.path, expr.index_var, expr.key_expr);
    case "loop_item":
      return expr.path.length > 0
        ? `${expr.var_name}.${expr.path.map(toSnakeCase).join(".")}`
        : expr.var_name;
    case "loop_index":
      return expr.var_name;
    case "param":
      return `params.${expr.name}`;
    case "literal_bool":
    case "literal_number":
      return String(expr.value);
    case "literal_string":
      return JSON.stringify(expr.value);
    case "literal_string_list":
      return `[${expr.values.join(",")}]`;
    case "literal_struct":
      return `{${Object.entries(expr.fields)
        .map(([k, v]) => `${k}:${formatExprBrief(v)}`)
        .join(",")}}`;
    case "literal_struct_list":
      return `[${expr.items
        .map(
          (item) =>
            `{${Object.entries(item)
              .map(([k, v]) => `${k}:${formatExprBrief(v)}`)
              .join(",")}}`,
        )
        .join(",")}]`;
    case "op_call":
      return `${expr.op}(${expr.args.map(formatExprBrief).join(",")})`;
    case "method_call":
      return `${expr.method}(${expr.args.map(formatExprBrief).join(",")})`;
    default:
      return expr.kind;
  }
}

function formatStatePath(path: string[], indexVar?: string, keyExpr?: IrExpr): string {
  const base = `self.${path.map(toSnakeCase).join(".")}`;
  if (keyExpr) return `${base}[key=${formatExprBrief(keyExpr)}]`;
  return indexVar ? `${base}[${indexVar}]` : base;
}

function toHexByte(n: number): string {
  return n.toString(16).padStart(2, "0");
}

function formatColorValue(r: number, g: number, b: number, a?: number): string {
  if (a === 0) return "transparent";
  if (a !== undefined && a < 1) {
    return `rgba(${r},${g},${b},${a})`;
  }
  return `#${toHexByte(r)}${toHexByte(g)}${toHexByte(b)}`;
}

function formatLocalOp(op: LocalStateOp): string {
  switch (op.op) {
    case "clipboard_write":
      return "clipboard_write";
    case "clipboard_read":
      return `clipboard_read:${op.target_field}`;
    case "widget_focus":
      return `focus:${op.target_id}`;
    case "widget_focus_next":
      return "focus_next";
    case "widget_focus_previous":
      return "focus_previous";
    case "widget_blur":
      return "blur";
    case "widget_snap_to_end":
      return `snap_to_end:${op.target_id}`;
    case "plugin_effect":
      return op.target_field
        ? `plugin:${op.plugin}.${op.command}->${op.target_field}`
        : `plugin:${op.plugin}.${op.command}`;
    case "set_struct_field":
    case "toggle_struct_field":
    case "toggle_struct_at":
      return `${op.op}:${op.field}.${op.struct_field}`;
    case "set_struct":
      return `set_struct:${op.field}`;
    default:
      return `${op.op}:${op.field}`;
  }
}

function formatAttrValue(val: IrValue): string | null {
  switch (val.kind) {
    case "string":
      return val.value;
    case "string_list":
      return val.values.join(",");
    case "number":
      return String(val.value);
    case "boolean":
      return String(val.value);
    case "color":
      return formatColorValue(val.r, val.g, val.b, val.a);
    case "gradient":
      return `linear(${val.angle_deg}deg, ${val.stops.map((s) => `${formatColorValue(s.r, s.g, s.b, s.a)}@${s.offset}`).join(", ")})`;
    case "image_asset":
      return `images/${val.file_name}`;
    case "length":
      if (val.mode === "fixed") return `${val.value}px`;
      if (val.mode === "portion") return `portion(${val.value})`;
      return val.mode;
    case "radius": {
      const { top_left, top_right, bottom_right, bottom_left } = val;
      if (top_left === top_right && top_right === bottom_right && bottom_right === bottom_left) {
        return String(top_left);
      }
      return `${top_left} ${top_right} ${bottom_right} ${bottom_left}`;
    }
    case "padding": {
      const { top, right, bottom, left } = val;
      if (top === right && right === bottom && bottom === left) {
        return String(top);
      }
      if (top === bottom && left === right) {
        return `${top} ${left}`;
      }
      return `${top} ${right} ${bottom} ${left}`;
    }
    case "shadow":
      return `rgba(${val.r},${val.g},${val.b},${val.a}) ${val.offset_x}px ${val.offset_y}px ${val.blur_radius}px`;
    case "state":
      return formatStatePath(val.path, val.index_var, val.key_expr);
    case "loop_item":
      return val.path.length > 0
        ? `${val.var_name}.${val.path.map(toSnakeCase).join(".")}`
        : val.var_name;
    case "loop_index":
      return val.var_name;
    case "expr":
      return `expr(${val.expr.kind})`;
    case "param":
      return `params.${val.name}`;
    case "route_pathname":
      return "route.pathname";
    case "route_hash":
      return "route.hash";
    case "route_query":
      return `query.${val.key}`;
    case "route_query_has":
      return `has_query(${val.key})`;
    case "route_is":
      return `route.is(${val.href})`;
    case "route_starts_with":
      return `route.startsWith(${val.prefix})`;
    case "route_can_go_back":
      return "route.can_go_back";
    case "route_can_go_forward":
      return "route.can_go_forward";
    case "route_is_loading":
      return "route.is_loading";
    case "route_has_error":
      return "route.has_error";
    case "route_error_message":
      return "route.error_message";
    case "router_action":
      return `Router::${val.action}`;
    case "route_action":
      return val.href ? `Router::${val.action}(${val.href})` : `Router::${val.action}`;
    case "theme_is_dark":
      return "theme.is_dark";
    case "theme_is_light":
      return "theme.is_light";
    case "theme_is_system":
      return "theme.is_system";
    case "theme_name":
      return "theme.current";
    case "theme_action":
      return `Theme::${val.action}`;
    case "contract_action":
      return `ContractAction(${val.variant})`;
    case "combined_action":
      return `CombinedAction(${val.actions.length})`;
    case "local_action":
      return `LocalAction(${val.ops.map(formatLocalOp).join(",")})`;
    case "local_setter":
      return `LocalSetter(${val.field})`;
    case "local_widget_action":
      return `LocalWidgetAction(${val.widgetKind}:${val.field})`;
    case "motion":
      return `duration=${val.duration}s delay=${val.delay}s repeat=${val.repeat < 0 ? "inf" : val.repeat}${val.keyframes ? " keyframes=65" : ""}`;
    case "table_spec":
      return `cols=${val.columns.length}`;
    case "pane_grid_spec":
      return `panes=${val.panes.length}`;
    case "chart_spec":
      return `${val.chart_type}(series=${val.series.length})`;
    case "lottie_asset":
      return `lottie/${val.asset_id}`;
    case "plugin_data":
      return `${val.plugin}:${val.type}`;
    case "node":
      return null;
  }
}

function renderChild(child: IrChild, indent: number): string {
  const pad = "  ".repeat(indent);
  switch (child.kind) {
    case "node":
      return renderNode(child.node, indent);
    case "text":
      return `${pad}<Text value="${escapeXml(child.value)}" />`;
    case "state":
      return `${pad}<Bind path="${escapeXml(formatStatePath(child.path, child.index_var, child.key_expr))}" />`;
    case "loop_item":
      return `${pad}<LoopItem path="${escapeXml(
        child.path.length > 0
          ? `${child.var_name}.${child.path.map(toSnakeCase).join(".")}`
          : child.var_name,
      )}" />`;
    case "loop_index":
      return `${pad}<LoopIndex name="${escapeXml(child.var_name)}" />`;
    case "expr":
      return `${pad}<Expr kind="${escapeXml(child.expr.kind)}" />`;
    case "param":
      return `${pad}<Param name="${escapeXml(child.name)}" />`;
    case "route_pathname":
      return `${pad}<RoutePathname />`;
    case "route_hash":
      return `${pad}<RouteHash />`;
    case "route_query":
      return `${pad}<RouteQuery key="${escapeXml(child.key)}" />`;
    case "route_error_message":
      return `${pad}<RouteErrorMessage />`;
    case "theme_name":
      return `${pad}<ThemeName />`;
  }
}

function renderNode(node: IrNode, indent: number): string {
  const pad = "  ".repeat(indent);
  const attrs: string[] = [];
  let fallbackNode: IrNode | null = null;

  for (const [key, val] of Object.entries(node.props)) {
    if (key === "fallback" && val.kind === "node") {
      fallbackNode = val.node;
      continue;
    }
    const formatted = formatAttrValue(val);
    if (formatted !== null) {
      attrs.push(`${key}="${escapeXml(formatted)}"`);
    }
  }

  if (node.attrs) {
    for (const [key, val] of Object.entries(node.attrs)) {
      const formatted = formatAttrValue(val);
      if (formatted !== null) {
        attrs.push(`${key}="${escapeXml(formatted)}"`);
      }
    }
  }

  if (node.data_styles) {
    for (const rule of node.data_styles) {
      const bits: string[] = [];
      const cond = formatAttrValue(rule.cond);
      if (cond !== null) bits.push(`when ${cond}`);
      if (rule.value !== undefined) bits.push(`=${rule.value}`);
      if (rule.props) {
        for (const [key, val] of Object.entries(rule.props)) {
          const formatted = formatAttrValue(val);
          if (formatted !== null) bits.push(`${key}=${formatted}`);
        }
      }
      attrs.push(`data-style-${rule.attr}="${escapeXml(bits.join(" "))}"`);
    }
  }

  if (node.states) {
    const prefixMap: Record<string, string> = {
      hovered: "hover",
      pressed: "active",
      disabled: "disabled",
    };
    for (const [stateKey, stateProps] of Object.entries(node.states)) {
      if (!stateProps) continue;
      const prefix = prefixMap[stateKey] ?? stateKey;
      for (const [key, val] of Object.entries(stateProps)) {
        const formatted = formatAttrValue(val);
        if (formatted !== null) {
          attrs.push(`${prefix}:${key}="${escapeXml(formatted)}"`);
        }
      }
    }
  }

  if (node.dark?.props) {
    for (const [key, val] of Object.entries(node.dark.props)) {
      const formatted = formatAttrValue(val);
      if (formatted !== null) {
        attrs.push(`dark:${key}="${escapeXml(formatted)}"`);
      }
    }
  }

  if (node.dark?.states) {
    const prefixMap: Record<string, string> = {
      hovered: "hover",
      pressed: "active",
      disabled: "disabled",
    };
    for (const [stateKey, stateProps] of Object.entries(node.dark.states)) {
      if (!stateProps) continue;
      const prefix = prefixMap[stateKey] ?? stateKey;
      for (const [key, val] of Object.entries(stateProps)) {
        const formatted = formatAttrValue(val);
        if (formatted !== null) {
          attrs.push(`dark:${prefix}:${key}="${escapeXml(formatted)}"`);
        }
      }
    }
  }

  if (node.dynamic_styles) {
    for (const [key, val] of Object.entries(node.dynamic_styles)) {
      const formatted = formatAttrValue(val);
      if (formatted !== null) {
        attrs.push(`dyn:${key}="${escapeXml(formatted)}"`);
      }
    }
  }

  if (node.dynamic_states) {
    const prefixMap: Record<string, string> = {
      hovered: "hover",
      pressed: "active",
      disabled: "disabled",
    };
    for (const [stateKey, stateProps] of Object.entries(node.dynamic_states)) {
      if (!stateProps) continue;
      const prefix = prefixMap[stateKey] ?? stateKey;
      for (const [key, val] of Object.entries(stateProps)) {
        const formatted = formatAttrValue(val);
        if (formatted !== null) {
          attrs.push(`dyn:${prefix}:${key}="${escapeXml(formatted)}"`);
        }
      }
    }
  }

  if (node.dynamic_dark_styles) {
    for (const [key, val] of Object.entries(node.dynamic_dark_styles)) {
      const formatted = formatAttrValue(val);
      if (formatted !== null) {
        attrs.push(`dyn:dark:${key}="${escapeXml(formatted)}"`);
      }
    }
  }

  if (node.tag === "Text" && node.children.length === 1) {
    const only = node.children[0]!;
    if (only.kind === "text") {
      attrs.push(`value="${escapeXml(only.value)}"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
    if (only.kind === "state") {
      attrs.push(`bind="${escapeXml(formatStatePath(only.path, only.index_var, only.key_expr))}"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
    if (only.kind === "loop_item") {
      const p =
        only.path.length > 0
          ? `${only.var_name}.${only.path.map(toSnakeCase).join(".")}`
          : only.var_name;
      attrs.push(`bind="${escapeXml(p)}"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
    if (only.kind === "param") {
      attrs.push(`param="${escapeXml(only.name)}"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
    if (only.kind === "route_pathname") {
      attrs.push(`bind="route.pathname"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
    if (only.kind === "route_hash") {
      attrs.push(`bind="route.hash"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
    if (only.kind === "route_query") {
      attrs.push(`query="${escapeXml(only.key)}"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
    if (only.kind === "route_error_message") {
      attrs.push(`bind="route.error_message"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
    if (only.kind === "theme_name") {
      attrs.push(`bind="theme.current"`);
      return `${pad}<Text${attrs.length ? " " + attrs.join(" ") : ""} />`;
    }
  }

  const attrString = attrs.length > 0 ? " " + attrs.join(" ") : "";

  if (node.children.length === 0 && !fallbackNode) {
    return `${pad}<${node.tag}${attrString} />`;
  }

  const lines: string[] = [`${pad}<${node.tag}${attrString}>`];
  for (const child of node.children) {
    lines.push(renderChild(child, indent + 1));
  }
  if (fallbackNode) {
    lines.push(`${pad}  <Fallback>`);
    lines.push(renderNode(fallbackNode, indent + 2));
    lines.push(`${pad}  </Fallback>`);
  }
  lines.push(`${pad}</${node.tag}>`);
  return lines.join("\n");
}

export function renderIrToXml(root: IrNode): string {
  return renderNode(root, 0);
}
