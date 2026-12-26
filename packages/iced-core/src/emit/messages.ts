import {
  StaticEvalError,
  matchHrefToRoute,
  parseHrefUrl,
  type IrChild,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import {
  emitPayloadMessageClosure,
  emitUnitMessageExpr,
} from "./actions.ts";
import type { EmitViewContext } from "./context.ts";
import { emitIrBoolExpr, emitIrExpr } from "./expr.ts";
import { STRING_RETURN_OPS } from "./ops.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  loopItemExpr,
  statePathExpr,
} from "./primitives.ts";

export { emitPayloadMessageClosure, emitUnitMessageExpr };

export function emitRouteTextExpr(
  child: Extract<
    IrChild,
    {
      kind:
        | "route_pathname"
        | "route_hash"
        | "route_query"
        | "route_error_message"
        | "theme_name";
    }
  >,
): string {
  switch (child.kind) {
    case "route_pathname":
      return "router.pathname()";
    case "route_hash":
      return `router.hash().unwrap_or("")`;
    case "route_query":
      return `router.query(${escapeRustString(child.key)}).unwrap_or("")`;
    case "route_error_message":
      return `router.error().unwrap_or("")`;
    case "theme_name":
      return "theme_mode.as_str()";
  }
}

export function emitTextChildren(
  children: IrChild[],
  tag: PrimitiveTag,
  ctx: EmitViewContext,
): string {
  if (children.length === 0) return `""`;
  if (children.length === 1) {
    const only = children[0]!;
    if (only.kind === "text") return escapeRustString(only.value);
    if (only.kind === "state") return `&${statePathExpr(only.path, ctx, only.source)}`;
    if (only.kind === "loop_item") {
      if (only.path.length === 0) {
        const ident = loopItemExpr(only.var_name, []);
        return ctx.loopItemOwned || ctx.loopItemLocalBorrow ? `${ident}.clone()` : ident;
      }
      return `&${loopItemExpr(only.var_name, only.path)}`;
    }
    if (only.kind === "loop_index") {
      return `${assertIdent(only.var_name, "loop index")}.to_string()`;
    }
    if (only.kind === "expr") {
      const code = emitIrExpr(only.expr, ctx);
      if (
        only.expr.kind === "op_call" &&
        STRING_RETURN_OPS.has(only.expr.op) &&
        !ctx.hoistPool?.isHoistedIdent(code)
      ) {
        return code;
      }
      return `${code}.to_string()`;
    }
    if (only.kind === "param") {
      return `params.${assertIdent(only.name, "route param")}`;
    }
    if (
      only.kind === "route_pathname" ||
      only.kind === "route_hash" ||
      only.kind === "route_query" ||
      only.kind === "route_error_message" ||
      only.kind === "theme_name"
    ) {
      return emitRouteTextExpr(only);
    }
    throw new StaticEvalError(`<${tag}> cannot contain nested widget node.`);
  }

  let fmtStr = "";
  const args: string[] = [];
  for (const child of children) {
    if (child.kind === "text") {
      fmtStr += child.value.replace(/\{/g, "{{").replace(/\}/g, "}}");
    } else if (child.kind === "state") {
      fmtStr += "{}";
      args.push(statePathExpr(child.path, ctx, child.source));
    } else if (child.kind === "loop_item") {
      fmtStr += "{}";
      args.push(loopItemExpr(child.var_name, child.path));
    } else if (child.kind === "loop_index") {
      fmtStr += "{}";
      args.push(assertIdent(child.var_name, "loop index"));
    } else if (child.kind === "expr") {
      fmtStr += "{}";
      args.push(emitIrExpr(child.expr, ctx));
    } else if (child.kind === "param") {
      fmtStr += "{}";
      args.push(`params.${assertIdent(child.name, "route param")}`);
    } else if (
      child.kind === "route_pathname" ||
      child.kind === "route_hash" ||
      child.kind === "route_query" ||
      child.kind === "route_error_message" ||
      child.kind === "theme_name"
    ) {
      fmtStr += "{}";
      args.push(emitRouteTextExpr(child));
    } else {
      throw new StaticEvalError(`<${tag}> cannot contain nested widget node.`);
    }
  }
  return `format!(${escapeRustString(fmtStr)}, ${args.join(", ")})`;
}

export function emitBoolExpr(
  val: IrValue,
  ctx: EmitViewContext,
  propName: string,
): string {
  if (val.kind === "expr") return emitIrBoolExpr(val.expr, ctx);
  if (val.kind === "state") {
    return emitIrBoolExpr({ kind: "state", path: val.path, source: val.source }, ctx);
  }
  if (val.kind === "loop_item") return loopItemExpr(val.var_name, val.path);
  if (val.kind === "boolean") return String(val.value);

  switch (val.kind) {
    case "route_can_go_back":
      return "router.can_go_back()";
    case "route_can_go_forward":
      return "router.can_go_forward()";
    case "route_is_loading":
      return "router.is_loading()";
    case "route_has_error":
      return "router.error().is_some()";
    case "route_query_has":
      return `router.query(${escapeRustString(val.key)}).is_some()`;
    case "route_starts_with":
      return `router.starts_with(${escapeRustString(val.prefix)})`;
    case "theme_is_dark":
      return "theme_mode.is_dark()";
    case "theme_is_light":
      return "theme_mode.is_light()";
    case "theme_is_system":
      return "theme_mode.is_system()";
    case "route_is": {
      const matched = matchHrefToRoute(val.href, ctx.mode.pages);
      if (!matched) {
        throw new StaticEvalError(`route.is("${val.href}") does not match any route in app/.`);
      }
      const { pathname } = parseHrefUrl(val.href);
      return `router.pathname() == ${escapeRustString(pathname)}`;
    }
    default:
      throw new StaticEvalError(
        `Prop "${propName}" expected boolean, state binding, or route predicate.`,
      );
  }
}

export function emitNegatedBoolExpr(
  val: IrValue,
  ctx: EmitViewContext,
  propName: string,
): string {
  if (val.kind === "boolean") return String(!val.value);
  const cond = emitBoolExpr(val, ctx, propName);
  let depth = 0;
  let hasTopLevelBinary = false;
  for (let i = 0; i < cond.length; i++) {
    const ch = cond[i]!;
    if (ch === "(" || ch === "[" || ch === "{") depth++;
    else if (ch === ")" || ch === "]" || ch === "}") depth = Math.max(0, depth - 1);
    else if (depth === 0 && /[ <=>!=&|]/.test(ch)) {
      hasTopLevelBinary = true;
      break;
    }
  }
  if (!hasTopLevelBinary && cond.startsWith("!")) return cond.slice(1);
  return hasTopLevelBinary ? `!(${cond})` : `!${cond}`;
}

export function emitShowCondition(node: IrNode, ctx: EmitViewContext): string {
  const when = node.props.when;
  if (!when) throw new StaticEvalError(`<Show> requires a "when" prop.`);
  return emitBoolExpr(when, ctx, "when");
}

export function emitStringRefExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = `""`,
): string {
  if (!val) return fallback;
  if (val.kind === "string") return escapeRustString(val.value);
  if (val.kind === "state") return `&${statePathExpr(val.path, ctx, val.source)}`;
  if (val.kind === "loop_item") {
    return val.path.length === 0
      ? loopItemExpr(val.var_name, [])
      : `&${loopItemExpr(val.var_name, val.path)}`;
  }
  throw new StaticEvalError(`Expected string or state binding, got "${val.kind}".`);
}

export function emitAsStrExpr(val: IrValue, ctx: EmitViewContext): string {
  if (val.kind === "string") return escapeRustString(val.value);
  if (val.kind === "state") return `${statePathExpr(val.path, ctx, val.source)}.as_str()`;
  if (val.kind === "loop_item") return `${loopItemExpr(val.var_name, val.path)}.as_str()`;
  throw new StaticEvalError(`Expected string or state binding, got "${val.kind}".`);
}

export function emitFloatValueExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = "0.0_f32",
): string {
  if (!val) return fallback;
  if (val.kind === "number") return formatFloat(val.value);
  if (val.kind === "state") return statePathExpr(val.path, ctx, val.source);
  if (val.kind === "loop_item") return loopItemExpr(val.var_name, val.path);
  throw new StaticEvalError(`Expected numeric value or state binding, got "${val.kind}".`);
}
