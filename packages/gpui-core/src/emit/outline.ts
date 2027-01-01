import type { IrChild, IrDocument, IrNode, RustContractSpec } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import { createViewHoistPool, type ViewHoistPool } from "./hoist.ts";

/**
 * Debug-mode (`opt-level = 0`) stack-frame outlining thresholds.
 *
 * In Rust Debug builds, LLVM does not overlap stack slots across `if/else` arms
 * or sibling builder chains within a single function. Because GPUI `Div`,
 * `Stateful<Div>`, and `Svg` temporaries carry `StyleRefinement` (~1 KiB each),
 * a single view function with hundreds of widgets can accumulate several MiB of
 * stack space and overflow macOS (8 MiB) or Windows (1 MiB) main-thread stacks.
 *
 * Outlining subtrees above modest IR-weight budgets into `#[inline(never)]`
 * helpers bounds every function's Debug stack frame to O(budget) (~30-80 KiB)
 * while leaving small views completely inline.
 */
export const OUTLINE_ROOT_THRESHOLD = 48;
export const OUTLINE_SUBTREE_THRESHOLD = 10;
export const OUTLINE_SHOW_CHAIN_BUDGET = 10;
export const OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT = 2;
export const OUTLINE_CHILDREN_CHUNK_WEIGHT = 20;
export const OUTLINE_CHILDREN_MAX_INLINE = 8;
export const OUTLINE_SINGLE_WRAPPER_MAX_DEPTH = 6;

/** Shortcut chunking thresholds for `AppState::match_shortcut`. */
export const SHORTCUT_OUTLINE_THRESHOLD = 16;
export const SHORTCUT_OUTLINE_CHUNK_SIZE = 12;

/**
 * Tokio-style threshold for boxing generated `PageState` / `LayoutStates` /
 * `BoundaryStates` payloads (`Box<State>`) so large page/layout state structs
 * never inflate `AppState` or `PageState::from_route` stack frames in Debug builds
 * while keeping tiny 1-3 scalar pages inline with zero heap allocation.
 */
export const STATE_BOX_LOCAL_FIELD_THRESHOLD = 4;

const HEAVY_LOCAL_STATE_KINDS: ReadonlySet<string> = new Set([
  "struct",
  "struct_list",
  "text_editor",
  "pane_grid",
  "markdown_items",
]);

/** Returns true when a unit's generated `State` should be heap-boxed (`Box<State>`). */
export function shouldBoxStateUnit(ir: IrDocument, contract?: RustContractSpec): boolean {
  const decls = ir.local_states ?? [];
  const contractFields = contract?.fields?.length ?? 0;
  if (decls.length + contractFields >= STATE_BOX_LOCAL_FIELD_THRESHOLD) return true;
  if (contract && (contract.structs?.length ?? 0) > 0) return true;
  return decls.some((d) => HEAVY_LOCAL_STATE_KINDS.has(d.kind));
}

/**
 * Extra Debug stack weight for GPUI `Svg` (1,456 B) and `Img` (1,392 B), which
 * store `Interactivity` inline on the stack (unlike `Div` = 120 B) and consume
 * ~13-14 KiB per chained builder call at `opt-level = 0`.
 */
const INLINE_INTERACTIVITY_TAGS: ReadonlySet<string> = new Set(["Svg", "Image"]);
const INLINE_INTERACTIVITY_WEIGHT_BONUS = 5;

const HEAVY_CONTROL_TAGS: ReadonlySet<string> = new Set([
  "Button",
  "GpuiButton",
  "Link",
  "Input",
  "GpuiInput",
  "TextEditor",
  "Select",
  "ComboBox",
  "Slider",
  "ScrollArea",
  "Motion",
  "Markdown",
  "GpuiMarkdown",
  "RichText",
  "Chart",
  "Lottie",
]);

function visitNestedPropNodes(node: IrNode, visit: (child: IrNode) => void): void {
  for (const val of Object.values(node.props)) {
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
}

/** Estimates Debug stack weight of an IR node (memoized per node). */
export function estimateIrNodeWeight(
  node: IrNode,
  cache: WeakMap<IrNode, number> = new WeakMap(),
): number {
  const cached = cache.get(node);
  if (cached !== undefined) return cached;

  let weight = 1;
  if (node.dark?.props && Object.keys(node.dark.props).length > 0) weight += 1;
  if (node.states && Object.keys(node.states).length > 0) weight += 1;
  if (node.data_styles && node.data_styles.length > 0) weight += 1;
  if (
    (node.dynamic_styles && Object.keys(node.dynamic_styles).length > 0) ||
    (node.dynamic_dark_styles && Object.keys(node.dynamic_dark_styles).length > 0)
  ) {
    weight += 1;
  }
  if (HEAVY_CONTROL_TAGS.has(node.tag)) weight += 1;
  if (INLINE_INTERACTIVITY_TAGS.has(node.tag)) weight += INLINE_INTERACTIVITY_WEIGHT_BONUS;

  visitNestedPropNodes(node, (nested) => {
    weight += estimateIrNodeWeight(nested, cache);
  });
  for (const child of node.children) {
    if (child.kind === "node") {
      weight += estimateIrNodeWeight(child.node, cache);
    }
  }

  cache.set(node, weight);
  return weight;
}

export function estimateIrChildWeight(
  child: IrChild,
  cache: WeakMap<IrNode, number> = new WeakMap(),
): number {
  return child.kind === "node" ? estimateIrNodeWeight(child.node, cache) : 1;
}

export function estimateIrChildrenWeight(
  children: readonly IrChild[],
  cache: WeakMap<IrNode, number> = new WeakMap(),
): number {
  let total = 0;
  for (const child of children) {
    total += estimateIrChildWeight(child, cache);
  }
  return total;
}

/** Returns true if `node` or any descendant contains a layout `<Slot>`. */
export function irNodeContainsSlot(
  node: IrNode,
  cache: WeakMap<IrNode, boolean> = new WeakMap(),
): boolean {
  const cached = cache.get(node);
  if (cached !== undefined) return cached;

  let found = node.tag === "Slot";
  if (!found) {
    visitNestedPropNodes(node, (nested) => {
      if (!found && irNodeContainsSlot(nested, cache)) found = true;
    });
  }
  if (!found) {
    for (const child of node.children) {
      if (child.kind === "node" && irNodeContainsSlot(child.node, cache)) {
        found = true;
        break;
      }
    }
  }

  cache.set(node, found);
  return found;
}

export function irChildContainsSlot(
  child: IrChild,
  cache: WeakMap<IrNode, boolean> = new WeakMap(),
): boolean {
  return child.kind === "node" && irNodeContainsSlot(child.node, cache);
}

export function irChildrenContainSlot(
  children: readonly IrChild[],
  cache: WeakMap<IrNode, boolean> = new WeakMap(),
): boolean {
  return children.some((child) => irChildContainsSlot(child, cache));
}

export type OutlinedGpuiReturnType =
  | "gpui::AnyElement"
  | "Vec<gpui::AnyElement>"
  | "Option<gpui::AnyElement>";

export interface OutlinedGpuiHelper {
  fnName: string;
  returnType: OutlinedGpuiReturnType;
  hoistPool: ViewHoistPool;
  body: string;
}

function makeHoistRoot(target: IrNode | readonly IrChild[]): IrNode {
  if (Array.isArray(target)) {
    return { tag: "Column", props: {}, children: [...target] };
  }
  return target as IrNode;
}

/**
 * Collects private `#[inline(never)] fn __draki_view_sub_<scope>_<N>(...)` helpers
 * for a single view unit. Inside `<For>` / `<Table>` scopes where loop variables
 * are in scope, falls back to `__draki_outline(|| -> R { ... })` so loop-bound
 * subtrees still execute in an isolated Debug stack frame.
 */
export class GpuiViewOutliner {
  private readonly scope: string;
  private readonly callArgs: string;
  public readonly helpers: OutlinedGpuiHelper[] = [];
  public needsClosureHelper = false;
  public readonly weightCache = new WeakMap<IrNode, number>();
  public readonly slotCache = new WeakMap<IrNode, boolean>();

  constructor(scope: string, callArgs: string) {
    this.scope = scope;
    this.callArgs = callArgs;
  }

  public canOutlineTopLevel(ctx: EmitViewContext, hasSlot: boolean): boolean {
    return (
      !hasSlot &&
      !ctx.inAppCx &&
      !ctx.tooltipCaptures &&
      !ctx.inLocalScope &&
      (ctx.loopIndexVars?.length ?? 0) === 0 &&
      (ctx.loopItemVars?.length ?? 0) === 0
    );
  }

  public canOutlineClosure(ctx: EmitViewContext): boolean {
    return !ctx.inAppCx && !ctx.tooltipCaptures;
  }

  public outlineExpr(
    ctx: EmitViewContext,
    returnType: OutlinedGpuiReturnType,
    hoistTarget: IrNode | readonly IrChild[],
    hasSlot: boolean,
    emitBody: (subCtx: EmitViewContext) => string,
  ): string {
    if (this.canOutlineTopLevel(ctx, hasSlot)) {
      const idx = this.helpers.length;
      const fnName = `__draki_view_sub_${this.scope}_${idx}`;
      const subHoistPool = createViewHoistPool(makeHoistRoot(hoistTarget));
      const placeholder: OutlinedGpuiHelper = {
        fnName,
        returnType,
        hoistPool: subHoistPool,
        body: "",
      };
      this.helpers.push(placeholder);
      const subCtx: EmitViewContext = {
        ...ctx,
        hoistPool: subHoistPool,
        inlineChainDepth: 0,
      };
      placeholder.body = emitBody(subCtx);
      return `${fnName}(${this.callArgs})`;
    }

    if (this.canOutlineClosure(ctx)) {
      this.needsClosureHelper = true;
      const subCtx: EmitViewContext = {
        ...ctx,
        inlineChainDepth: 0,
      };
      const body = emitBody(subCtx);
      return `__draki_outline(|| -> ${returnType} { ${body} })`;
    }

    return emitBody(ctx);
  }

  /** Emits all collected `#[inline(never)]` helper functions with the unit's parameter signature. */
  public materializeHelperFns(fnParams: readonly string[]): string[] {
    return this.helpers.map((h) =>
      [
        "#[inline(never)]",
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast, clippy::too_many_arguments, clippy::vec_init_then_push)]",
        `fn ${h.fnName}(`,
        ...fnParams,
        `) -> ${h.returnType} {`,
        ...h.hoistPool.emitLetStatements("    "),
        `    ${h.body}`,
        "}",
      ].join("\n"),
    );
  }
}

/** Emits the shared `#[inline(never)]` closure outline wrapper used inside `<For>` / `<Table>` scopes. */
export function emitGpuiOutlineClosureHelper(): string[] {
  return [
    "#[inline(never)]",
    "#[allow(dead_code)]",
    "fn __draki_outline<R>(f: impl FnOnce() -> R) -> R {",
    "    f()",
    "}",
  ];
}

/** Returns a derived context with incremented linear single-child wrapper depth when outlining is active. */
export function nextOutlineChainCtx(ctx: EmitViewContext): EmitViewContext {
  if (!ctx.outliner) return ctx;
  return { ...ctx, inlineChainDepth: (ctx.inlineChainDepth ?? 0) + 1 };
}
