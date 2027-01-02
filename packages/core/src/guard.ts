import {
  getActiveTargetInfo,
  withComponentScope,
  withContextValue,
  withLoopIndexVar,
  type DrakiContext,
} from "./context.ts";
import { lowerChartSpec } from "./guard/chart_lower.ts";
import { lowerPaneGridSpec, lowerTableSpec } from "./guard/complex_widgets.ts";
import { flattenRichTextChildren } from "./guard/rich_text.ts";
import {
  PROP_ALIASES,
  lowerExplicitProp,
  type ValidationContext,
} from "./guard/prop_lower.ts";
import {
  lowerBoolOrBinding,
  lowerEventHandler,
  stateBindingToIr,
} from "./guard/prop_helpers.ts";
import {
  assertNoDynamicStateBranching,
  describeInvalidValue,
  isPromiseLike,
  isRawComponentNode,
  isRawFragment,
  isRawHNode,
} from "./guard/source_guard.ts";
import { applyAutoWidgetStateAndInvariants } from "./guard/widget_state.ts";
import { withComponentStack } from "./jsx-runtime.ts";
import { applyStaggerToMotionChildren, lowerMotionProps, type StaggerConfig } from "./motion.ts";
import {
  DRAKI_EXPR_KIND_SYMBOL,
  getListElemKind,
  makeElemExpr,
  makeNumExpr,
} from "./ops.ts";
import { createLoopItemProxy, extractBinding } from "./proxy.ts";
import { getActiveStylePlugin } from "./style/plugin.ts";
import {
  partitionInlineStyles,
  transformStylesToIr,
  type LoweredDataRule,
} from "./style/transform.ts";
import { isReactElementLike, tryLowerReactIconElement } from "./svg.ts";
import {
  StaticEvalError,
  DRAKI_CONTEXT_PROVIDER_SYMBOL,
  type DrakiBinding,
  type InteractionState,
  type IrChild,
  type IrDataStyleRule,
  type IrDebugMeta,
  type IrExpr,
  type IrNode,
  type IrValue,
  type PrimitiveLowerContext,
  type RawComponentNode,
} from "./types.ts";

export { assertNoDynamicStateBranching };

const CHART_SKIP_PROPS = new Set([
  "chartType", "type", "data", "labels", "labelKey", "series", "smooth",
  "curve", "stacking", "horizontal", "grid", "axes", "legend", "legendPosition",
  "interactiveLegend", "tooltip", "showValues", "connectNulls", "animate",
  "zoomable", "donutRatio", "barRadius", "startAngle", "endAngle", "xAxis",
  "yAxis", "yAxisRight", "referenceLines", "referenceBands", "emptyText",
]);

const DATA_PASSTHROUGH_BINDINGS = new Set([
  "route_pathname", "route_hash", "route_query", "route_query_has",
  "route_is", "route_starts_with", "route_can_go_back", "route_can_go_forward",
  "route_is_loading", "route_has_error", "route_error_message",
  "theme_is_dark", "theme_is_light", "theme_is_system", "theme_name",
]);

const MOTION_ALLOWED_KEYS = new Set([
  "initial",
  "animate",
  "exit",
  "whileHover",
  "whileTap",
  "variants",
  "transition",
  "when",
  "clip",
  "unmountOnExit",
  "skipInitialEnter",
  "layout",
  "layoutId",
]);

const CLASS_TOKEN_SPLIT_CACHE = new Map<string, string[]>();
const CLASS_SPLIT_CACHE_MAX = 2048;

function splitClassTokens(rawJoined: string): string[] {
  const cached = CLASS_TOKEN_SPLIT_CACHE.get(rawJoined);
  if (cached !== undefined) return cached;
  const tokens = rawJoined.split(/\s+/).filter(Boolean);
  if (CLASS_TOKEN_SPLIT_CACHE.size >= CLASS_SPLIT_CACHE_MAX) CLASS_TOKEN_SPLIT_CACHE.clear();
  CLASS_TOKEN_SPLIT_CACHE.set(rawJoined, tokens);
  return tokens;
}

function lowerDataAttrValue(tag: string, rawKey: string, value: unknown): IrValue {
  if (typeof value === "boolean") return { kind: "boolean", value };
  if (typeof value === "string") return { kind: "string", value };
  if (typeof value === "number" && Number.isFinite(value)) return { kind: "number", value };
  const binding = extractBinding(value);
  if (binding) {
    if (binding.kind === "state") {
      if (binding.path.length === 0) {
        throw new StaticEvalError(`Cannot pass root "state" proxy directly to <${tag} ${rawKey}={...}>; access a concrete field.`, { tag, prop: rawKey });
      }
      return {
        kind: "state",
        path: binding.path,
        ...(binding.source ? { source: binding.source } : {}),
        ...(binding.index_var ? { index_var: binding.index_var } : {}),
        ...(binding.key_expr ? { key_expr: binding.key_expr } : {}),
      };
    }
    if (binding.kind === "expr") return { kind: "expr", expr: binding.expr };
    if (binding.kind === "loop_item") return { kind: "loop_item", var_name: binding.varName, path: binding.path };
    if (binding.kind === "loop_index") return { kind: "loop_index", var_name: binding.varName };
    if (binding.kind === "param") return { kind: "param", name: binding.name };
    if (DATA_PASSTHROUGH_BINDINGS.has(binding.kind)) return binding as IrValue;
  }
  throw new StaticEvalError(
    `Unsupported value for <${tag} ${rawKey}={...}>: found ${describeInvalidValue(value)}. Expected boolean, string, number, or symbolic state/expr/loop/route/theme binding.`,
    { tag, prop: rawKey },
  );
}

function matchesStaticDataAttr(
  attrVal: Extract<IrValue, { kind: "boolean" | "string" | "number" }>,
  ruleValue: string | undefined,
): boolean {
  if (ruleValue !== undefined) return String(attrVal.value) === ruleValue;
  if (attrVal.kind === "boolean") return attrVal.value;
  if (attrVal.kind === "string") return attrVal.value.length > 0;
  return attrVal.value !== 0;
}

function foldStaticDataRule(
  rule: LoweredDataRule,
  props: Record<string, IrValue>,
  darkProps: Record<string, IrValue>,
  states: Partial<Record<InteractionState, Record<string, IrValue>>>,
  darkStates: Partial<Record<InteractionState, Record<string, IrValue>>>,
): void {
  for (const [k, v] of Object.entries(rule.props)) {
    props[k] = v;
    if (!(k in rule.darkProps)) delete darkProps[k];
  }
  Object.assign(darkProps, rule.darkProps);
  for (const [sk, sp] of Object.entries(rule.states)) {
    if (!sp) continue;
    const sKey = sk as InteractionState;
    const bucket = (states[sKey] ??= {});
    const darkRuleSp = rule.darkStates[sKey];
    for (const [k, v] of Object.entries(sp)) {
      bucket[k] = v;
      if (darkStates[sKey] && !(darkRuleSp && k in darkRuleSp)) {
        delete darkStates[sKey]![k];
        if (Object.keys(darkStates[sKey]!).length === 0) delete darkStates[sKey];
      }
    }
  }
  for (const [sk, sp] of Object.entries(rule.darkStates)) {
    if (sp) Object.assign((darkStates[sk as InteractionState] ??= {}), sp);
  }
}

function lowerBindingChild(binding: DrakiBinding, tag: string, allowStateChild: boolean): IrChild {
  const ensureText = (label: string) => {
    if (!allowStateChild) throw new StaticEvalError(`${label} cannot be placed directly inside <${tag}>. Wrap it in a text primitive.`, { tag });
  };
  if (binding.kind === "param") { ensureText(`Symbolic route param "params.${binding.name}"`); return { kind: "param", name: binding.name }; }
  if (
    binding.kind === "route_pathname" ||
    binding.kind === "route_hash" ||
    binding.kind === "route_query" ||
    binding.kind === "route_error_message" ||
    binding.kind === "theme_name"
  ) {
    ensureText(`Symbolic route/theme value "${binding.kind}"`);
    return binding;
  }
  if (binding.kind === "loop_item") { ensureText(`Symbolic loop item "${binding.varName}"`); return { kind: "loop_item", var_name: binding.varName, path: binding.path }; }
  if (binding.kind === "loop_index") { ensureText(`Symbolic loop index "${binding.varName}"`); return { kind: "loop_index", var_name: binding.varName }; }
  if (binding.kind === "expr") { ensureText("Symbolic expression"); return { kind: "expr", expr: binding.expr }; }
  if (binding.kind !== "state") {
    throw new StaticEvalError(`Boolean route expression "${binding.kind}" cannot be rendered as text child of <${tag}>; pass it to <Show when={...}>.`, { tag });
  }
  if (binding.path.length === 0) throw new StaticEvalError(`Cannot render root "state" proxy directly inside <${tag}>; access a concrete field.`, { tag });
  ensureText(`Symbolic state binding "state.${binding.path.join(".")}"`);
  return {
    kind: "state",
    path: binding.path,
    ...(binding.source ? { source: binding.source } : {}),
    ...(binding.index_var ? { index_var: binding.index_var } : {}),
    ...(binding.key_expr ? { key_expr: binding.key_expr } : {}),
  };
}

function exprDependsOnLoopVars(expr: IrExpr, itemVar: string, indexVar: string): boolean {
  switch (expr.kind) {
    case "loop_item":
      return expr.var_name === itemVar;
    case "loop_index":
      return expr.var_name === indexVar;
    case "state":
      return (
        expr.index_var === indexVar ||
        (expr.key_expr !== undefined && exprDependsOnLoopVars(expr.key_expr, itemVar, indexVar))
      );
    case "op_call":
    case "method_call":
      return expr.args.some((arg) => exprDependsOnLoopVars(arg, itemVar, indexVar));
    case "op_lambda":
      return exprDependsOnLoopVars(expr.body, itemVar, indexVar);
    case "literal_struct":
      return Object.values(expr.fields).some((f) => exprDependsOnLoopVars(f, itemVar, indexVar));
    case "literal_struct_list":
      return expr.items.some((row) =>
        Object.values(row).some((f) => exprDependsOnLoopVars(f, itemVar, indexVar)),
      );
    default:
      return false;
  }
}

function lowerForKeyExpr(
  rawKey: unknown,
  itemProxy: unknown,
  indexProxy: unknown,
  itemVar: string,
  indexVar: string,
  componentStack: readonly string[] | undefined,
): { irValue: IrValue; irExpr: IrExpr } {
  if (typeof rawKey !== "function") {
    throw new StaticEvalError(
      `<For key={...}> expects a function (item, index) => keyExpr, got ${describeInvalidValue(rawKey)}.`,
      { tag: "For", prop: "key" },
    );
  }
  const rawResult = withComponentStack(componentStack, () =>
    (rawKey as (item: unknown, index: unknown) => unknown)(itemProxy, indexProxy),
  );
  const binding = extractBinding(rawResult);
  if (!binding) {
    throw new StaticEvalError(
      `<For key={...}> must return a symbolic string/number expression, loop item field, or loop index (got ${describeInvalidValue(rawResult)}).`,
      { tag: "For", prop: "key" },
    );
  }
  const exprKind =
    typeof rawResult === "object" && rawResult !== null
      ? (rawResult as Record<symbol, unknown>)[DRAKI_EXPR_KIND_SYMBOL]
      : undefined;
  if (exprKind !== undefined && exprKind !== "str" && exprKind !== "num") {
    throw new StaticEvalError(
      `<For key={...}> must return a symbolic string or numeric expression, got "${String(exprKind)}" expression.`,
      { tag: "For", prop: "key" },
    );
  }

  let lowered: { irValue: IrValue; irExpr: IrExpr } | undefined;
  if (binding.kind === "loop_item") {
    const ir = { kind: "loop_item" as const, var_name: binding.varName, path: binding.path };
    lowered = { irValue: ir, irExpr: ir };
  } else if (binding.kind === "loop_index") {
    const ir = { kind: "loop_index" as const, var_name: binding.varName };
    lowered = { irValue: ir, irExpr: ir };
  } else if (binding.kind === "state" && binding.path.length > 0) {
    const ir = stateBindingToIr(binding);
    lowered = { irValue: ir, irExpr: ir };
  } else if (binding.kind === "expr") {
    if (binding.expr.kind === "literal_string" || binding.expr.kind === "literal_number") {
      throw new StaticEvalError(
        `<For key={...}> must return a symbolic string/number expression, loop item field, or loop index (got constant literal).`,
        { tag: "For", prop: "key" },
      );
    }
    lowered = { irValue: { kind: "expr", expr: binding.expr }, irExpr: binding.expr };
  }

  if (!lowered) {
    throw new StaticEvalError(
      `<For key={...}> must return a symbolic loop_item, loop_index, or string/number expression, got "${binding.kind}" binding.`,
      { tag: "For", prop: "key" },
    );
  }

  if (!exprDependsOnLoopVars(lowered.irExpr, itemVar, indexVar)) {
    throw new StaticEvalError(
      `<For key={...}> expression must depend on the current loop's item ("${itemVar}") or index ("${indexVar}") parameter; loop-invariant or outer-loop key expressions produce duplicate keys for every row.`,
      { tag: "For", prop: "key" },
    );
  }

  return lowered;
}

function getContextProviderTarget(node: RawComponentNode): DrakiContext<unknown> | null {
  const ctx = node.type[DRAKI_CONTEXT_PROVIDER_SYMBOL];
  return ctx ? (ctx as DrakiContext<unknown>) : null;
}

function invokeComponentNode(node: RawComponentNode): unknown {
  const ownerStack = node.debug?.componentStack ?? [];
  const nextStack = [...ownerStack, node.name];
  const evaluated = withComponentScope(node.name, () =>
    withComponentStack(nextStack, () => node.type(node.props)),
  );
  if (isPromiseLike(evaluated)) {
    throw new StaticEvalError(
      `Component <${node.name}> returned a Promise. Async components are forbidden in compile-time TSX evaluation.`,
      { tag: node.name },
    );
  }
  if (isReactElementLike(evaluated)) {
    const loweredSvg = tryLowerReactIconElement(evaluated);
    if (loweredSvg) {
      loweredSvg.debug = {
        componentStack: nextStack,
        ...(node.debug?.source ? { source: { ...node.debug.source } } : {}),
      };
      return loweredSvg;
    }
    throw new StaticEvalError(
      `Component <${node.name}> returned a non-SVG React element. Only static SVG icon libraries (e.g. react-icons, lucide-react) can be lowered to native primitives.`,
      { tag: node.name },
    );
  }
  return evaluated;
}

function flattenChildren(rawChildren: unknown[], out: unknown[] = []): unknown[] {
  for (const child of rawChildren) {
    if (child === null || child === undefined || typeof child === "boolean") continue;
    if (Array.isArray(child)) { flattenChildren(child, out); continue; }
    if (isRawFragment(child)) { flattenChildren(child.children, out); continue; }
    out.push(child);
  }
  return out;
}

function lowerChildItems(
  rawItems: unknown[],
  tag: string,
  allowWidgetChild: boolean,
  allowStateChild: boolean,
  ctx: ValidationContext,
  out: IrChild[],
): void {
  for (const child of flattenChildren(rawItems)) {
    if (isRawComponentNode(child)) {
      const providerCtx = getContextProviderTarget(child);
      if (providerCtx) {
        const providerChildren =
          child.props.children === undefined || child.props.children === null
            ? []
            : Array.isArray(child.props.children)
              ? child.props.children
              : [child.props.children];
        withContextValue(providerCtx, child.props.value, () => {
          lowerChildItems(providerChildren, tag, allowWidgetChild, allowStateChild, ctx, out);
        });
        continue;
      }
      const expanded = invokeComponentNode(child);
      lowerChildItems([expanded], tag, allowWidgetChild, allowStateChild, ctx, out);
      continue;
    }
    if (typeof child === "string" || typeof child === "number") {
      if (typeof child === "number" && !Number.isFinite(child)) {
        throw new StaticEvalError(`Invalid non-finite number child inside <${tag}>.`, { tag });
      }
      out.push({ kind: "text", value: String(child) });
      continue;
    }
    const binding = extractBinding(child);
    if (binding) {
      out.push(lowerBindingChild(binding, tag, allowStateChild));
      continue;
    }
    if (isRawHNode(child)) {
      if (!allowWidgetChild) {
        throw new StaticEvalError(
          `<${tag}> cannot contain nested widget node <${child.tag}>; only strings, numbers, and state bindings are supported.`,
          { tag },
        );
      }
      out.push({ kind: "node", node: validateNodeInner(child, ctx) });
      continue;
    }
    if (isReactElementLike(child)) {
      const lowered = tryLowerReactIconElement(child);
      if (lowered) {
        if (!allowWidgetChild) {
          throw new StaticEvalError(`<${tag}> cannot contain nested icon/SVG node.`, { tag });
        }
        out.push({ kind: "node", node: validateNodeInner(lowered, ctx) });
        continue;
      }
    }
    throw new StaticEvalError(
      `Invalid child inside <${tag}>: found ${describeInvalidValue(child)}. Only primitive nodes, text literals, and symbolic state bindings are allowed.`,
      { tag },
    );
  }
}

function validateSingleFromRawList(rawItems: unknown[], ctx: ValidationContext): IrNode {
  const flat = flattenChildren(rawItems);
  if (flat.length === 1) {
    return validateNodeInner(flat[0], ctx);
  }
  const nodes: IrNode[] = [];
  for (const item of flat) {
    if (isRawComponentNode(item)) {
      const providerCtx = getContextProviderTarget(item);
      if (providerCtx) {
        const providerChildren =
          item.props.children === undefined || item.props.children === null
            ? []
            : Array.isArray(item.props.children)
              ? item.props.children
              : [item.props.children];
        const inner = withContextValue(providerCtx, item.props.value, () =>
          validateSingleFromRawList(providerChildren, ctx),
        );
        nodes.push(inner);
        continue;
      }
      const expanded = invokeComponentNode(item);
      const subFlat = flattenChildren([expanded]);
      for (const sub of subFlat) {
        nodes.push(validateNodeInner(sub, ctx));
      }
      continue;
    }
    nodes.push(validateNodeInner(item, ctx));
  }
  if (nodes.length === 1) {
    return nodes[0]!;
  }
  throw new StaticEvalError(
    `Expected a single primitive H-Tree node, got ${nodes.length} nodes.`,
  );
}

function validateForCallbackOutput(rendered: unknown, ctx: ValidationContext): IrNode {
  if (isPromiseLike(rendered)) {
    throw new StaticEvalError(
      `<For> render callback cannot be async or return a Promise.`,
      { tag: "For" },
    );
  }
  if (rendered === null || rendered === undefined || typeof rendered === "boolean") {
    throw new StaticEvalError(
      `<For> render callback must return a single primitive H-Tree element (got ${String(rendered)}). Filter items via list.filter(...) or wrap conditional content in <Show>.`,
      { tag: "For" },
    );
  }
  if (isRawFragment(rendered) || Array.isArray(rendered)) {
    const rawList = Array.isArray(rendered) ? rendered : rendered.children;
    const flat = flattenChildren(rawList);
    if (flat.length === 0) {
      throw new StaticEvalError(
        `<For> render callback returned an empty Fragment/array; wrap conditional content in <Show> or filter items via list.filter(...).`,
        { tag: "For" },
      );
    }
    if (flat.length > 1) {
      throw new StaticEvalError(
        `<For> render callback must return a single root primitive element, got ${flat.length} sibling elements; wrap them in a layout container such as <Row> or <Column>.`,
        { tag: "For" },
      );
    }
    return validateForCallbackOutput(flat[0], ctx);
  }
  return validateNodeInner(rendered, ctx);
}

export interface ValidateOptions {
  allowSlot?: boolean;
  /** Expected named slots when validating a layout (defaults to ["children"] when allowSlot is true). */
  expectedSlots?: readonly string[];
}

export function validateAndLowerNode(raw: unknown, options: ValidateOptions = {}): IrNode {
  const allowSlot = options.allowSlot ?? false;
  const expectedSlots = allowSlot ? (options.expectedSlots ?? ["children"]) : [];
  const ctx: ValidationContext = {
    allowSlot,
    allowedSlots: new Set(expectedSlots),
    seenSlots: new Map(),
  };
  const root = validateNodeInner(raw, ctx);
  if (ctx.allowSlot) {
    for (const slotName of expectedSlots) {
      if ((ctx.seenSlots.get(slotName) ?? 0) === 0) {
        throw new StaticEvalError(
          `Layout component must render its {${slotName}} slot exactly once, but no {${slotName}} slot was found.`,
          { tag: "Slot" },
        );
      }
    }
  }
  return root;
}

function buildDebugMeta(
  rawDebug: IrDebugMeta | undefined,
  classParts?: string[],
  dataAttrKeys?: string[],
  testId?: string,
): IrDebugMeta | undefined {
  const hasClass = Boolean(classParts && classParts.length > 0);
  const hasDataAttrs = Boolean(dataAttrKeys && dataAttrKeys.length > 0);
  const resolvedTestId = testId ?? rawDebug?.testId;
  if (!rawDebug && !hasClass && !hasDataAttrs && !resolvedTestId) return undefined;

  const meta: IrDebugMeta = {};
  if (rawDebug?.id !== undefined) meta.id = rawDebug.id;
  if (resolvedTestId !== undefined) meta.testId = resolvedTestId;
  if (rawDebug?.componentStack && rawDebug.componentStack.length > 0) {
    meta.componentStack = [...rawDebug.componentStack];
  }
  if (rawDebug?.source) {
    meta.source = { ...rawDebug.source };
  }
  if (hasClass) {
    meta.className = classParts!.length === 1 ? classParts![0]! : classParts!.join(" ");
  } else if (rawDebug?.className) {
    meta.className = rawDebug.className;
  }
  if (hasDataAttrs) {
    meta.dataAttrs = [...dataAttrKeys!];
  } else if (rawDebug?.dataAttrs && rawDebug.dataAttrs.length > 0) {
    meta.dataAttrs = [...rawDebug.dataAttrs];
  }
  return Object.keys(meta).length > 0 ? meta : undefined;
}

function validateNodeInner(raw: unknown, ctx: ValidationContext): IrNode {
  if (isRawComponentNode(raw)) {
    const providerCtx = getContextProviderTarget(raw);
    if (providerCtx) {
      const providerChildren =
        raw.props.children === undefined || raw.props.children === null
          ? []
          : Array.isArray(raw.props.children)
            ? raw.props.children
            : [raw.props.children];
      return withContextValue(providerCtx, raw.props.value, () =>
        validateSingleFromRawList(providerChildren, ctx),
      );
    }
    return validateNodeInner(invokeComponentNode(raw), ctx);
  }
  if (isRawFragment(raw)) {
    return validateSingleFromRawList(raw.children, ctx);
  }
  if (!isRawHNode(raw) && isReactElementLike(raw)) {
    const lowered = tryLowerReactIconElement(raw);
    if (lowered) return validateNodeInner(lowered, ctx);
  }
  if (!isRawHNode(raw)) {
    throw new StaticEvalError(
      `Expected a primitive H-Tree node at root, got ${describeInvalidValue(raw)}.`,
    );
  }

  const { tag, spec, rawProps, rawChildren } = raw;

  if (tag === "Slot") {
    const slotName = typeof rawProps.name === "string" && rawProps.name.length > 0 ? rawProps.name : "children";
    if (!ctx.allowSlot) throw new StaticEvalError(`{${slotName}} slot is only allowed inside layout.tsx components.`, { tag: "Slot" });
    if (!ctx.allowedSlots.has(slotName)) throw new StaticEvalError(`Unexpected slot "{${slotName}}" in layout.tsx.`, { tag: "Slot" });
    const count = (ctx.seenSlots.get(slotName) ?? 0) + 1;
    ctx.seenSlots.set(slotName, count);
    if (count > 1) throw new StaticEvalError(`Layout component rendered {${slotName}} more than once. Child Element ownership can only be placed in one slot.`, { tag: "Slot" });
    const slotDebug = buildDebugMeta(raw.debug);
    return {
      tag: "Slot",
      props: { name: { kind: "string", value: slotName } },
      children: [],
      ...(slotDebug ? { debug: slotDebug } : {}),
    };
  }

  // 1. Collect Tailwind `class` / `className` sugar and `data-*` attributes.
  const classParts: string[] = [];
  for (const key of ["class", "className"] as const) {
    const val = rawProps[key];
    if (val === undefined) continue;
    if (typeof val !== "string") throw new StaticEvalError(`Expected static string for <${tag} ${key}={...}>, got ${describeInvalidValue(val)}.`, { tag, prop: key });
    const trimmed = val.trim();
    if (trimmed.length > 0) classParts.push(trimmed);
  }
  const dataAttrs: Record<string, IrValue> = {};
  const attrs: Record<string, IrValue> = {};
  let dataAttrKeys: string[] | undefined;
  for (const [rawKey, value] of Object.entries(rawProps)) {
    if (!rawKey.startsWith("data-") || value === undefined) continue;
    const attr = rawKey.slice(5);
    if (attr.length === 0) throw new StaticEvalError(`Empty data attribute name "data-" on <${tag}>.`, { tag, prop: rawKey });
    const lowered = lowerDataAttrValue(tag, rawKey, value);
    dataAttrs[attr] = lowered;
    attrs[rawKey] = lowered;
    (dataAttrKeys ??= []).push(attr);
  }

  // 2. Transform `class` / `className` (via installed StylePlugin) and inline `style={{ ... }}`
  //    through the single built-in CSS-to-IR Attribute Transform.
  const props: Record<string, IrValue> = {};
  const states: Partial<Record<InteractionState, Record<string, IrValue>>> = {};
  const darkProps: Record<string, IrValue> = {};
  const darkStates: Partial<Record<InteractionState, Record<string, IrValue>>> = {};
  const dataStyles: IrDataStyleRule[] = [];

  let resolvedClassStyles;
  if (classParts.length > 0) {
    const rawClassStr = classParts.length === 1 ? classParts[0]! : classParts.join(" ");
    const tokens = splitClassTokens(rawClassStr);
    if (tokens.length > 0) {
      const stylePlugin = getActiveStylePlugin();
      if (!stylePlugin) {
        throw new StaticEvalError(
          `Class styling ("${tokens.join(" ")}") on <${tag}> requires a Draki style plugin. ` +
            `Install "@draki/tailwind" (e.g. \`draki add @draki/tailwind\`) or use standard style={{ ... }}.`,
          { tag, prop: "class" },
        );
      }
      resolvedClassStyles = stylePlugin.resolveTokens(tokens);
    }
  }

  const partitionedStyle =
    tag !== "Motion" && rawProps.style !== undefined
      ? partitionInlineStyles(rawProps.style, tag, "style")
      : undefined;
  const inlineDeclarations =
    partitionedStyle && partitionedStyle.declarations.length > 0
      ? partitionedStyle.declarations
      : undefined;
  const dynamicStyles = partitionedStyle?.dynamicStyles;

  const partitionedHoverStyle =
    tag !== "Motion" && rawProps.hoverStyle !== undefined
      ? partitionInlineStyles(rawProps.hoverStyle, tag, "hoverStyle")
      : undefined;
  const inlineHoverDeclarations =
    partitionedHoverStyle && partitionedHoverStyle.declarations.length > 0
      ? partitionedHoverStyle.declarations
      : undefined;
  const dynamicHoverStyles = partitionedHoverStyle?.dynamicStyles;

  const partitionedDarkStyle =
    tag !== "Motion" && rawProps.darkStyle !== undefined
      ? partitionInlineStyles(rawProps.darkStyle, tag, "darkStyle")
      : undefined;
  const inlineDarkDeclarations =
    partitionedDarkStyle && partitionedDarkStyle.declarations.length > 0
      ? partitionedDarkStyle.declarations
      : undefined;
  const dynamicDarkStyles = partitionedDarkStyle?.dynamicStyles;

  if (
    resolvedClassStyles ||
    inlineDeclarations ||
    inlineHoverDeclarations ||
    inlineDarkDeclarations
  ) {
    const transformed = transformStylesToIr({
      tag,
      spec,
      ...(resolvedClassStyles ? { classStyles: resolvedClassStyles } : {}),
      ...(inlineDeclarations ? { inlineDeclarations } : {}),
      ...(inlineHoverDeclarations ? { inlineHoverDeclarations } : {}),
      ...(inlineDarkDeclarations ? { inlineDarkDeclarations } : {}),
    });

    Object.assign(props, transformed.props);
    Object.assign(darkProps, transformed.darkProps);
    for (const [sk, sp] of Object.entries(transformed.states)) {
      if (sp) states[sk as InteractionState] = { ...sp };
    }
    for (const [sk, sp] of Object.entries(transformed.darkStates)) {
      if (sp) darkStates[sk as InteractionState] = { ...sp };
    }

    for (const rule of transformed.dataRules) {
      const attrVal = dataAttrs[rule.attr];
      if (attrVal === undefined) continue;
      if (attrVal.kind === "boolean" || attrVal.kind === "string" || attrVal.kind === "number") {
        if (matchesStaticDataAttr(attrVal, rule.value)) {
          foldStaticDataRule(rule, props, darkProps, states, darkStates);
        }
      } else {
        dataStyles.push({
          attr: rule.attr,
          ...(rule.value !== undefined ? { value: rule.value } : {}),
          cond: attrVal,
          ...(Object.keys(rule.props).length > 0 ? { props: rule.props } : {}),
          ...(Object.keys(rule.states).length > 0 ? { states: rule.states } : {}),
          ...(Object.keys(rule.darkProps).length > 0 ? { dark_props: rule.darkProps } : {}),
          ...(Object.keys(rule.darkStates).length > 0 ? { dark_states: rule.darkStates } : {}),
        });
      }
    }
  }

  // 3. Apply explicit semantic props (CSS styles are strictly owned by `style` & `className`).
  let pendingStagger: StaggerConfig | undefined;
  if (tag === "Motion") {
    for (const rawKey of Object.keys(rawProps)) {
      if (rawProps[rawKey] !== undefined && !MOTION_ALLOWED_KEYS.has(rawKey)) {
        throw new StaticEvalError(
          `Unsupported prop "${rawKey}" on <Motion>. Supported props: initial, animate, exit, whileHover, whileTap, variants, transition, when, clip, unmountOnExit, skipInitialEnter, layout, layoutId.`,
          { tag: "Motion", prop: rawKey },
        );
      }
    }
    const loweredMotion = lowerMotionProps(rawProps);
    props.motion = loweredMotion.spec;
    pendingStagger = loweredMotion.stagger;
    if (rawProps.when !== undefined) {
      props.when = lowerExplicitProp(spec, "when", "when", rawProps.when, ctx, validateNodeInner);
    }
  } else {
    let pluginConsumedKeys: ReadonlySet<string> | undefined;
    if (spec.lowerProps) {
      const activeTarget = getActiveTargetInfo();
      const lowerCtx: PrimitiveLowerContext = {
        tag,
        engine: activeTarget.engine,
        capabilities: activeTarget.capabilities,
        lowerValue(rawKey: string, value: unknown): IrValue {
          if (typeof value === "string") return { kind: "string", value };
          if (typeof value === "number" && Number.isFinite(value)) {
            return { kind: "number", value };
          }
          if (typeof value === "boolean") return { kind: "boolean", value };
          if (Array.isArray(value) && value.every((v) => typeof v === "string")) {
            return { kind: "string_list", values: [...value] };
          }
          const binding = extractBinding(value);
          if (binding?.kind === "state" && binding.path.length > 0) {
            return stateBindingToIr(binding);
          }
          if (binding?.kind === "loop_item") {
            return { kind: "loop_item", var_name: binding.varName, path: binding.path };
          }
          if (binding?.kind === "loop_index") {
            return { kind: "loop_index", var_name: binding.varName };
          }
          if (binding?.kind === "expr") return { kind: "expr", expr: binding.expr };
          if (binding?.kind === "param") return { kind: "param", name: binding.name };
          if (binding && DATA_PASSTHROUGH_BINDINGS.has(binding.kind)) {
            return binding as IrValue;
          }
          throw new StaticEvalError(
            `Non-statically-evaluable value in <${tag} ${rawKey}={...}>: found ${describeInvalidValue(value)}.`,
            { tag, prop: rawKey },
          );
        },
        lowerEventHandler(rawKey: string, value: unknown): IrValue {
          return lowerEventHandler(tag, rawKey, value);
        },
        lowerBool(rawKey: string, value: unknown): IrValue {
          return lowerBoolOrBinding(tag, rawKey, value);
        },
        lowerChildNode(childRaw: unknown): IrNode {
          return validateNodeInner(childRaw, ctx);
        },
      };
      const consumed = spec.lowerProps(rawProps, props, lowerCtx);
      if (consumed) pluginConsumedKeys = consumed;
    }

    for (const [rawKey, value] of Object.entries(rawProps)) {
      if (
        value === undefined ||
        rawKey === "class" ||
        rawKey === "className" ||
        rawKey === "style" ||
        rawKey === "hoverStyle" ||
        rawKey === "darkStyle" ||
        rawKey.startsWith("data-")
      ) {
        continue;
      }
      if (pluginConsumedKeys?.has(rawKey)) {
        if (rawKey.startsWith("aria-") && rawKey in props) {
          attrs[rawKey] = props[rawKey]!;
        } else if (rawKey === "ariaLabel" && "aria-label" in props) {
          attrs["aria-label"] = props["aria-label"]!;
        } else if (rawKey === "role" && "role" in props) {
          attrs.role = props.role!;
        }
        continue;
      }
      if (rawKey.startsWith("aria-")) {
        if (rawKey.length === 5) {
          throw new StaticEvalError(`Empty aria attribute name "aria-" on <${tag}>.`, {
            tag,
            prop: rawKey,
          });
        }
        attrs[rawKey] = lowerDataAttrValue(tag, rawKey, value);
        continue;
      }
      if (rawKey === "role" && !spec.allowedProps.has("role")) {
        attrs.role = lowerDataAttrValue(tag, rawKey, value);
        continue;
      }
      if (tag === "For" && rawKey === "key") continue;
      if (tag === "Table" && (rawKey === "rows" || rawKey === "columns")) continue;
      if (tag === "PaneGrid" && rawKey === "panes") continue;
      if (tag === "Chart" && CHART_SKIP_PROPS.has(rawKey)) continue;
      const canonicalKey = PROP_ALIASES[rawKey] ?? rawKey;
      const loweredProp = lowerExplicitProp(spec, rawKey, canonicalKey, value, ctx, validateNodeInner);
      props[canonicalKey] = loweredProp;
      if (rawKey === "role") {
        attrs.role = loweredProp;
      }
    }
    if (tag === "Table") {
      props.table_spec = withComponentStack(raw.debug?.componentStack, () =>
        lowerTableSpec(rawProps, ctx, validateNodeInner),
      );
    }
    if (tag === "PaneGrid") props.pane_grid_spec = lowerPaneGridSpec(rawProps, props, ctx, validateNodeInner);
    if (tag === "Chart") props.chart_spec = lowerChartSpec(rawProps);
  }

  if ("window_drag" in props) {
    const dragVal = props.window_drag;
    delete props.window_drag;
    if (dragVal?.kind === "boolean" && dragVal.value) {
      if (
        props.window_control_area !== undefined &&
        (props.window_control_area.kind !== "string" || props.window_control_area.value !== "drag")
      ) {
        throw new StaticEvalError(
          `Conflicting windowControlArea and windowDrag props on <${tag}>.`,
          { tag, prop: "windowDrag" },
        );
      }
      props.window_control_area = { kind: "string", value: "drag" };
    }
  } else if (
    spec.allowedProps.has("window_control_area") &&
    props.window_control_area === undefined &&
    dataAttrs["window-drag"] !== undefined
  ) {
    const dw = dataAttrs["window-drag"];
    if (
      (dw.kind === "boolean" && dw.value) ||
      (dw.kind === "string" && (dw.value === "" || dw.value === "true" || dw.value === "drag"))
    ) {
      props.window_control_area = { kind: "string", value: "drag" };
    }
  }

  // 4. Core primitive invariants & compiler-managed widget internal state.
  applyAutoWidgetStateAndInvariants(tag, props);

  if (tag === "For") {
    if (!("each" in props)) {
      throw new StaticEvalError(`<For> requires an "each" prop (e.g. each={state.items}).`, { tag: "For", prop: "each" });
    }
    const flatForChildren = flattenChildren(rawChildren);
    if (flatForChildren.length !== 1 || typeof flatForChildren[0] !== "function") {
      throw new StaticEvalError(`<For> expects a single render function child: <For each={state.items}>{(item) => ...}</For>.`, { tag: "For" });
    }
    const depth = ctx.loopDepth ?? 0;
    const itemVar = depth === 0 ? "item" : `item_${depth}`;
    const indexVar = depth === 0 ? "index" : `index_${depth}`;
    if (depth > 0) {
      props.item_var = { kind: "string", value: itemVar };
      props.index_var = { kind: "string", value: indexVar };
    }
    const listElemKind = getListElemKind(rawProps.each);
    const itemProxy = listElemKind
      ? makeElemExpr({ kind: "loop_item", varName: itemVar, path: [] }, listElemKind)
      : createLoopItemProxy(itemVar);
    const indexProxy = makeNumExpr({ kind: "loop_index", varName: indexVar });

    let keyIrExpr: IrExpr | undefined;
    if (rawProps.key !== undefined) {
      const loweredKey = lowerForKeyExpr(
        rawProps.key,
        itemProxy,
        indexProxy,
        itemVar,
        indexVar,
        raw.debug?.componentStack,
      );
      props.key_expr = loweredKey.irValue;
      keyIrExpr = loweredKey.irExpr;
    }

    const childCtx: ValidationContext = { ...ctx, loopDepth: depth + 1 };
    const bodyNode = withLoopIndexVar(
      indexVar,
      () => {
        const rendered = withComponentStack(raw.debug?.componentStack, () =>
          (flatForChildren[0] as (item: unknown, index: unknown) => unknown)(
            itemProxy,
            indexProxy,
          ),
        );
        return validateForCallbackOutput(rendered, childCtx);
      },
      keyIrExpr,
    );
    const testId = dataAttrs.testid?.kind === "string" ? dataAttrs.testid.value : undefined;
    const forDebug = buildDebugMeta(raw.debug, classParts, dataAttrKeys, testId);
    return {
      tag: "For",
      props,
      ...(Object.keys(attrs).length > 0 ? { attrs } : {}),
      children: [{ kind: "node", node: bodyNode }],
      ...(forDebug ? { debug: forDebug } : {}),
    };
  }

  // 5. Lower & validate children recursively.
  const children: IrChild[] = [];
  const allowWidgetChild = spec.allowWidgetChild ?? true;
  const allowStateChild = spec.allowStateChild ?? false;
  lowerChildItems(rawChildren, tag, allowWidgetChild, allowStateChild, ctx, children);

  if (pendingStagger) applyStaggerToMotionChildren(children, pendingStagger);

  const finalChildren = tag === "RichText" ? flattenRichTextChildren(children) : children;
  const node: IrNode = { tag, props, children: finalChildren };
  if (Object.keys(attrs).length > 0) node.attrs = attrs;
  if (Object.keys(states).length > 0) node.states = states;
  const hasDarkProps = Object.keys(darkProps).length > 0;
  const hasDarkStates = Object.keys(darkStates).length > 0;
  if (hasDarkProps || hasDarkStates) {
    node.dark = {
      ...(hasDarkProps ? { props: darkProps } : {}),
      ...(hasDarkStates ? { states: darkStates } : {}),
    };
  }
  if (dataStyles.length > 0) node.data_styles = dataStyles;
  if (dynamicStyles && Object.keys(dynamicStyles).length > 0) {
    node.dynamic_styles = dynamicStyles;
  }
  if (dynamicHoverStyles && Object.keys(dynamicHoverStyles).length > 0) {
    node.dynamic_states = { hovered: dynamicHoverStyles };
  }
  if (dynamicDarkStyles && Object.keys(dynamicDarkStyles).length > 0) {
    node.dynamic_dark_styles = dynamicDarkStyles;
  }
  const testId = dataAttrs.testid?.kind === "string" ? dataAttrs.testid.value : undefined;
  const debug = buildDebugMeta(raw.debug, classParts, dataAttrKeys, testId);
  if (debug) node.debug = debug;
  return node;
}
