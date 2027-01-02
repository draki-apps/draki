import {
  StaticEvalError,
  matchHrefToRoute,
  parseHrefUrl,
  type IrChild,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import { STRING_RETURN_OPS } from "../ops_emit.ts";
import { resolveLoopItemRustType, resolveStateExprRustType } from "./actions.ts";
import { isLoopItemOwned, type EmitViewContext } from "./context.ts";
import {
  emitIrBoolExpr,
  emitIrExpr,
  emitStatePathExpr,
  resolveUiStateField,
} from "./expr.ts";
import {
  assertIdent,
  escapeRustString,
  formatFloat,
  loopItemExpr,
} from "./primitives.ts";

function captureTooltipValue(
  ctx: EmitViewContext,
  initExpr: string,
  cloneOnUse: boolean,
): string {
  const captures = ctx.tooltipCaptures!;
  const name = `__draki_tt_${captures.length}`;
  captures.push({ name, init: initExpr });
  return cloneOnUse ? `${name}.clone()` : name;
}

function isStaticOrCopyThemeValue(val: IrValue): boolean {
  return (
    val.kind === "string" ||
    val.kind === "boolean" ||
    val.kind === "number" ||
    val.kind === "theme_is_dark" ||
    val.kind === "theme_is_light" ||
    val.kind === "theme_is_system" ||
    val.kind === "theme_name"
  );
}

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

/** `gpui::SharedString` for the active theme name without allocating (`ThemeMode::as_str` is `&'static str`). */
const THEME_NAME_SHARED_STRING = "gpui::SharedString::new_static(theme_mode.as_str())";

/**
 * Drops empty static text children and merges adjacent static text children so single-child
 * fast paths (`"..."`, `SharedString::new(...)`) apply to e.g. `{""}{state.name}`.
 */
export function normalizeTextChildren(children: readonly IrChild[]): IrChild[] {
  const out: IrChild[] = [];
  for (const child of children) {
    if (child.kind === "text") {
      if (child.value.length === 0) continue;
      const prev = out[out.length - 1];
      if (prev && prev.kind === "text") {
        out[out.length - 1] = { ...prev, value: prev.value + child.value };
        continue;
      }
    }
    out.push(child);
  }
  return out;
}

function isStringLikeRustType(rustType: string | undefined): boolean {
  if (!rustType) return false;
  const stripped = rustType.replace(/^(?:&\s*(?:'[A-Za-z0-9_]+\s+)?(?:mut\s+)?)*/, "").trim();
  const norm = stripped.replace(/^::/, "");
  return (
    norm === "String" ||
    norm === "str" ||
    norm === "std::string::String" ||
    norm === "alloc::string::String" ||
    norm === "gpui::SharedString" ||
    norm === "SharedString"
  );
}

/**
 * Returns a `&str` expression for a UI-state or contract-state binding statically known to be a
 * `String` / `&str` field (or scoped string lookup), or `undefined` when the type is unknown / non-string.
 */
function emitKnownStringStateRef(
  child: Extract<IrChild, { kind: "state" }>,
  ctx: EmitViewContext,
): string | undefined {
  const info = resolveUiStateField(child.path, ctx, child.source, child.index_var, child.key_expr);
  if (info) {
    if (info.fieldKind !== "string") return undefined;
    const code = emitStatePathExpr(child.path, ctx, child.source, child.index_var, child.key_expr);
    return info.isScoped ? code : `AsRef::<str>::as_ref(&${code})`;
  }
  const rustTy = resolveStateExprRustType(
    child.path,
    ctx,
    child.source,
    child.index_var,
    child.key_expr,
  );
  if (!isStringLikeRustType(rustTy)) return undefined;
  const code = emitStatePathExpr(child.path, ctx, child.source, child.index_var, child.key_expr);
  return `&${code}`;
}

/**
 * Emits an owned `String`, `gpui::SharedString`, or `&'static str` expression suitable for GPUI
 * `.child(...)` or `SharedString::from(...)` (never a borrowed non-`'static` `&str`).
 */
export function emitOwnedTextChildren(
  rawChildren: IrChild[],
  tag: PrimitiveTag,
  ctx: EmitViewContext,
): string {
  const children = normalizeTextChildren(rawChildren);
  if (children.length === 0) return `""`;
  if (ctx.tooltipCaptures) {
    const needsCapture = children.some(
      (c) => c.kind !== "text" && c.kind !== "theme_name" && c.kind !== "loop_index",
    );
    if (needsCapture) {
      const outerExpr = emitOwnedTextChildren(children, tag, {
        ...ctx,
        tooltipCaptures: undefined,
      });
      return captureTooltipValue(ctx, `(${outerExpr}).to_string()`, true);
    }
  }
  if (children.length === 1) {
    const only = children[0]!;
    if (only.kind === "text") return escapeRustString(only.value);
    if (only.kind === "state") {
      const strRef = emitKnownStringStateRef(only, ctx);
      if (strRef) return `gpui::SharedString::new(${strRef})`;
      return `${emitStatePathExpr(only.path, ctx, only.source, only.index_var, only.key_expr)}.to_string()`;
    }
    if (only.kind === "loop_item") {
      const itemExpr = loopItemExpr(only.var_name, only.path);
      const itemRustTy = resolveLoopItemRustType(only.var_name, only.path, ctx);
      if (isStringLikeRustType(itemRustTy)) {
        return `gpui::SharedString::new(&${itemExpr})`;
      }
      return `${itemExpr}.to_string()`;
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
      return `gpui::SharedString::new(params.${assertIdent(only.name, "route param")})`;
    }
    if (only.kind === "theme_name") return THEME_NAME_SHARED_STRING;
    if (
      only.kind === "route_pathname" ||
      only.kind === "route_hash" ||
      only.kind === "route_query" ||
      only.kind === "route_error_message"
    ) {
      return `gpui::SharedString::new(${emitRouteTextExpr(only)})`;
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
      args.push(emitStatePathExpr(child.path, ctx, child.source, child.index_var, child.key_expr));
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
  if (ctx.tooltipCaptures && !isStaticOrCopyThemeValue(val)) {
    const outerExpr = emitBoolExpr(val, { ...ctx, tooltipCaptures: undefined }, propName);
    return captureTooltipValue(ctx, outerExpr, false);
  }
  if (val.kind === "expr") return emitIrBoolExpr(val.expr, ctx);
  if (val.kind === "state") {
    return emitIrBoolExpr(
      {
        kind: "state",
        path: val.path,
        ...(val.source ? { source: val.source } : {}),
        ...(val.index_var ? { index_var: val.index_var } : {}),
        ...(val.key_expr ? { key_expr: val.key_expr } : {}),
      },
      ctx,
    );
  }
  if (val.kind === "loop_item") {
    return emitIrBoolExpr({ kind: "loop_item", var_name: val.var_name, path: val.path }, ctx);
  }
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

export function emitShowCondition(node: IrNode, ctx: EmitViewContext): string {
  const when = node.props.when;
  if (!when) throw new StaticEvalError(`<Show> requires a "when" prop.`);
  return emitBoolExpr(when, ctx, "when");
}

/** Emits a `&str` expression for props like `value`, `placeholder`, `source`. */
export function emitAsStrExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = `""`,
): string {
  if (!val) return fallback;
  if (ctx.tooltipCaptures && !isStaticOrCopyThemeValue(val)) {
    const outerExpr = emitAsStrExpr(val, { ...ctx, tooltipCaptures: undefined }, fallback);
    const varName = captureTooltipValue(ctx, `(${outerExpr}).to_string()`, false);
    return `${varName}.as_str()`;
  }
  if (val.kind === "string") return escapeRustString(val.value);
  if (val.kind === "state") {
    const code = emitStatePathExpr(val.path, ctx, val.source, val.index_var, val.key_expr);
    const info = resolveUiStateField(val.path, ctx, val.source, val.index_var, val.key_expr);
    if (info?.fieldKind === "text_editor") return `${code}.text()`;
    if (info?.isScoped && info.fieldKind === "string") {
      return code;
    }
    return `AsRef::<str>::as_ref(&${code})`;
  }
  if (val.kind === "loop_item") {
    return `AsRef::<str>::as_ref(&${loopItemExpr(val.var_name, val.path)})`;
  }
  if (val.kind === "expr") {
    return `AsRef::<str>::as_ref(&${emitIrExpr(val.expr, ctx)})`;
  }
  if (val.kind === "param") {
    return `params.${assertIdent(val.name, "route param")}`;
  }
  if (
    val.kind === "route_pathname" ||
    val.kind === "route_hash" ||
    val.kind === "route_query" ||
    val.kind === "route_error_message" ||
    val.kind === "theme_name"
  ) {
    return emitRouteTextExpr(val);
  }
  throw new StaticEvalError(`Expected string or state/expr binding, got "${val.kind}".`);
}

/** Emits an owned `String` (or `&'static str`) expression for props like `label`, `source`, `tooltip`. */
export function emitOwnedStringExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = `""`,
): string {
  if (!val) return fallback;
  if (val.kind === "string") return escapeRustString(val.value);
  if (ctx.tooltipCaptures && !isStaticOrCopyThemeValue(val)) {
    const outerExpr = emitOwnedStringExpr(val, { ...ctx, tooltipCaptures: undefined }, fallback);
    return captureTooltipValue(ctx, `(${outerExpr}).to_string()`, true);
  }
  return `${emitAsStrExpr(val, ctx, fallback)}.to_string()`;
}

/**
 * Emits a `gpui::SharedString` expression for string props consumed as `impl Into<SharedString>`
 * (or `impl Into<Text>`): static literals / theme names use the zero-alloc
 * `SharedString::new_static`, dynamic bindings use `SharedString::new(&str)` (one inline-or-Arc
 * copy instead of `to_string()` + `String -> SharedString` conversion).
 */
export function emitSharedStringExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = `""`,
): string {
  if (!val) return `gpui::SharedString::new_static(${fallback})`;
  if (val.kind === "string") {
    return `gpui::SharedString::new_static(${escapeRustString(val.value)})`;
  }
  if (val.kind === "theme_name") return THEME_NAME_SHARED_STRING;
  if (ctx.tooltipCaptures) return emitOwnedStringExpr(val, ctx, fallback);
  return `gpui::SharedString::new(${emitAsStrExpr(val, ctx, fallback)})`;
}

export function emitFloatValueExpr(
  val: IrValue | undefined,
  ctx: EmitViewContext,
  fallback = "0.0_f32",
): string {
  if (!val) return fallback;
  if (ctx.tooltipCaptures && val.kind !== "number" && val.kind !== "loop_index") {
    const outerExpr = emitFloatValueExpr(val, { ...ctx, tooltipCaptures: undefined }, fallback);
    return captureTooltipValue(ctx, outerExpr, false);
  }
  if (val.kind === "number") return formatFloat(val.value);
  if (val.kind === "state") {
    return `(${emitStatePathExpr(val.path, ctx, val.source, val.index_var, val.key_expr)}) as f32`;
  }
  if (val.kind === "loop_item") {
    const code = loopItemExpr(val.var_name, val.path);
    return !isLoopItemOwned(val.var_name, ctx) && val.path.length === 0
      ? `(*${code}) as f32`
      : `(${code}) as f32`;
  }
  if (val.kind === "loop_index") {
    return `(${assertIdent(val.var_name, "loop index")}) as f32`;
  }
  if (val.kind === "expr") {
    const code = emitIrExpr(val.expr, ctx);
    const borrowed =
      (val.expr.kind === "op_var" && (!val.expr.path || val.expr.path.length === 0)) ||
      (val.expr.kind === "loop_item" &&
        !isLoopItemOwned(val.expr.var_name, ctx) &&
        val.expr.path.length === 0);
    return borrowed ? `(*${code}) as f32` : `(${code}) as f32`;
  }
  throw new StaticEvalError(`Expected numeric value or state binding, got "${val.kind}".`);
}
