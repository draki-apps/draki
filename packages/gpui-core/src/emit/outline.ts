import type { IrChild, IrNode } from "@draki/core";
import type { EmitViewContext } from "./context.ts";

/**
 * Placeholder substituted with the enclosing view function's argument list once its exact
 * parameter list is known (see {@link finalizeOutlinedView}).
 */
export const OUTLINED_VIEW_ARGS_TOKEN = "__DRAKI_OUTLINED_VIEW_ARGS__";

export interface OutlinedShowArmHelper {
  name: string;
  body: string;
}

/** Per-view-function sink collecting `#[inline(never)]` outlined `<Show>` arm helpers. */
export interface OutlinedHelperSink {
  /** Unique per-unit scope (e.g. `page_home`) keeping helper names file-unique. */
  scope: string;
  helpers: OutlinedShowArmHelper[];
}

/** Arms with at least this many IR nodes are outlined when the chain has {@link SHOW_CHAIN_MIN_ARMS}+ arms. */
export const SHOW_ARM_OUTLINE_MIN_NODES = 16;
/** Arms with at least this many IR nodes are always outlined. */
export const SHOW_ARM_OUTLINE_ALWAYS_NODES = 40;
export const SHOW_CHAIN_MIN_ARMS = 4;

function visitIrNodeChildren(n: IrNode, visit: (child: IrNode) => void): void {
  for (const val of Object.values(n.props)) {
    if (val.kind === "node") {
      visit(val.node);
    } else if (val.kind === "table_spec") {
      for (const col of val.columns) {
        if (col.header_node) visit(col.header_node);
        if (col.cell) visit(col.cell);
        if (col.static_cells) {
          for (const c of col.static_cells) visit(c);
        }
      }
    } else if (val.kind === "pane_grid_spec") {
      for (const pane of val.panes) visit(pane.body);
    }
  }
  for (const child of n.children) {
    if (child.kind === "node") visit(child.node);
  }
}

/** Counts IR nodes (including node-valued props) and the `{children}` slots within `children`. */
function measureIrChildren(children: readonly IrChild[]): { nodes: number; hasSlot: boolean } {
  let nodes = 0;
  let hasSlot = false;
  const visit = (n: IrNode): void => {
    nodes += 1;
    if (n.tag === "Slot") hasSlot = true;
    visitIrNodeChildren(n, visit);
  };
  for (const child of children) {
    if (child.kind === "node") visit(child.node);
    else nodes += 1;
  }
  return { nodes, hasSlot };
}

/** Counts IR nodes (including node-valued props such as `fallback`) within `children`. */
export function countIrNodes(children: readonly IrChild[]): number {
  return measureIrChildren(children).nodes;
}

/**
 * Whether a `<Show>` arm is large enough to be outlined into its own `#[inline(never)]`
 * helper (keeping the enclosing view function's Debug stack frame small), and whether the
 * current emission context allows it: the view function's parameter list must be known
 * (`ctx.outlinedHelpers`), no `<For>` loop variables may be live, we must not be inside an
 * `&mut App` / tooltip closure, and the arm must not render a layout `{children}` slot.
 */
export function shouldOutlineShowArm(
  children: readonly IrChild[],
  totalArms: number,
  ctx: EmitViewContext,
): boolean {
  if (!ctx.outlinedHelpers) return false;
  if ((ctx.loopIndexVars?.length ?? 0) > 0 || (ctx.loopItemVars?.length ?? 0) > 0) return false;
  if (ctx.inAppCx || ctx.tooltipCaptures) return false;
  if (children.length === 0) return false;
  const { nodes, hasSlot } = measureIrChildren(children);
  if (hasSlot) return false;
  return (
    (totalArms >= SHOW_CHAIN_MIN_ARMS && nodes >= SHOW_ARM_OUTLINE_MIN_NODES) ||
    nodes >= SHOW_ARM_OUTLINE_ALWAYS_NODES
  );
}

const DRAKI_IDENT_RE = /(?<![\w:])__draki_[A-Za-z0-9_]+\b(?!\s*\()/g;
const OUTLINED_HELPER_PREFIX = "__draki_show_arm_";

function addIdents(list: string, bound: Set<string>): void {
  for (const part of list.split(",")) {
    const ident = part.split(":")[0]!.replace(/[()&\s]|\bmut\b/g, "");
    if (ident.length > 0) bound.add(ident);
  }
}

/**
 * Returns true when `body` references a `__draki_*` local (e.g. hoisted `__draki_cN` CSE
 * bindings) that is not bound inside `body` itself, i.e. it captures an enclosing local and
 * therefore cannot be moved into a standalone helper function.
 */
export function hasUnboundDrakiLocals(body: string): boolean {
  const used = new Set<string>();
  for (const m of body.matchAll(DRAKI_IDENT_RE)) {
    if (!m[0].startsWith(OUTLINED_HELPER_PREFIX)) used.add(m[0]);
  }
  if (used.size === 0) return false;
  const bound = new Set<string>();
  for (const m of body.matchAll(/\blet\s+(?:mut\s+)?(__draki_[A-Za-z0-9_]+)\b/g)) bound.add(m[1]!);
  for (const m of body.matchAll(/\bfor\s+\(?([A-Za-z0-9_,\s]+?)\)?\s+in\b/g)) addIdents(m[1]!, bound);
  for (const m of body.matchAll(/\blet\s+Some\(\s*(__draki_[A-Za-z0-9_]+)\s*\)\s*=/g)) {
    bound.add(m[1]!);
  }
  for (const m of body.matchAll(/(?:\bmove\s*|[(,]\s*)\|([^|]*)\|/g)) addIdents(m[1]!, bound);
  for (const name of used) {
    if (!bound.has(name)) return true;
  }
  return false;
}

/**
 * Attempts to outline an already-emitted `<Show>` arm `body` (a `gpui::AnyElement`
 * expression) into a helper. Returns the helper call expression, or `undefined` when the
 * body captures enclosing locals and must stay inline.
 */
export function outlineShowArmBody(body: string, ctx: EmitViewContext): string | undefined {
  const sink = ctx.outlinedHelpers;
  if (!sink || hasUnboundDrakiLocals(body)) return undefined;
  const name = `${OUTLINED_HELPER_PREFIX}${sink.scope}_${sink.helpers.length}`;
  sink.helpers.push({ name, body });
  return `${name}(${OUTLINED_VIEW_ARGS_TOKEN})`;
}

/** Creates a fresh outlined-helper sink for one view function scope. */
export function createOutlinedHelperSink(scope: string): OutlinedHelperSink {
  return { scope, helpers: [] };
}

/**
 * Finalizes a view function body: substitutes the outlined-helper argument placeholder with
 * the view function's exact parameter names and returns the helper definitions, which share
 * the view function's exact parameter list and types (minus by-value `gpui::AnyElement`
 * layout slots, which outlined arms never reference).
 */
export function finalizeOutlinedView(
  body: string,
  sink: OutlinedHelperSink | undefined,
  fnParams: readonly string[],
): { body: string; helperDefs: string[] } {
  if (!sink || sink.helpers.length === 0) return { body, helperDefs: [] };
  const helperParams = fnParams.filter((line) => !/:\s*gpui::AnyElement\s*,?\s*$/.test(line));
  const args = helperParams
    .map((line) => {
      const m = /^\s*([A-Za-z_][A-Za-z0-9_]*)\s*:/.exec(line);
      if (!m) throw new Error(`Cannot derive outlined helper argument from parameter: ${line}`);
      return m[1]!;
    })
    .join(", ");
  const substitute = (code: string): string => code.split(OUTLINED_VIEW_ARGS_TOKEN).join(args);
  const helperDefs = sink.helpers.map((helper) =>
    [
      "#[inline(never)]",
      "#[allow(unused_variables, clippy::too_many_arguments, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
      `fn ${helper.name}(`,
      ...helperParams,
      ") -> gpui::AnyElement {",
      `    ${substitute(helper.body)}`,
      "}",
    ].join("\n"),
  );
  return { body: substitute(body), helperDefs };
}
