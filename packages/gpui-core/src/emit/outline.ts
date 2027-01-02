import type { IrChild, IrDocument, IrNode, RustContractSpec } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import { createViewHoistPool, type ViewHoistPool } from "./hoist.ts";

/**
 * Debug-mode (`opt-level = 0`) stack-frame outlining thresholds.
 *
 * In Rust Debug builds, LLVM does not overlap stack slots across `if/else` arms
 * or sibling builder chains within a single function. Because GPUI `Div` and
 * `Stateful<Div>` temporaries carry `StyleRefinement`, a single view function
 * with hundreds of inline widgets can accumulate multi-MiB stack frames.
 *
 * Tuned budgets keep every function's Debug stack frame strictly bounded
 * (`< 32-48 KiB`, well under the 64 KiB budget) while coalescing small leaf and
 * sibling subtrees to slash outlined micro-function boilerplate by 3x-10x.
 */
export const OUTLINE_ROOT_THRESHOLD = 48;
export const OUTLINE_SUBTREE_THRESHOLD = 24;
export const OUTLINE_SHOW_CHAIN_BUDGET = 12;
export const OUTLINE_SHOW_CHAIN_MIN_ARM_WEIGHT = 10;
export const OUTLINE_SHOW_INLINE_ACCUM_BUDGET = 24;
export const OUTLINE_CHILDREN_CHUNK_WEIGHT = 44;
export const OUTLINE_CHILDREN_MAX_INLINE = 18;
export const OUTLINE_SINGLE_WRAPPER_MAX_DEPTH = 6;
export const OUTLINE_DEEP_WRAPPER_MIN_WEIGHT = 4;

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
 * Extra Debug stack weight for non-compact GPUI `gpui::svg()` (1,456 B) and
 * `gpui::img()` (1,392 B), which store `Interactivity` inline on the stack.
 * Compact `render_svg_icon` / `render_img_compact` calls pass scalar args (< 100 B)
 * and therefore do not incur the inline-interactivity penalty.
 */
const INLINE_INTERACTIVITY_WEIGHT_BONUS = 5;

const COMPACT_SVG_PROPS: ReadonlySet<string> = new Set([
  "content",
  "width",
  "height",
  "color",
  "opacity",
  "flex_shrink",
  "test_id",
  "id",
]);

const COMPACT_IMG_PROPS: ReadonlySet<string> = new Set([
  "src",
  "file_path",
  "handle",
  "content_fit",
  "width",
  "height",
  "radius",
  "opacity",
  "test_id",
  "id",
]);

function usesInlineInteractivityBuilder(node: IrNode): boolean {
  if (node.tag !== "Svg" && node.tag !== "Image") return false;
  if (
    (node.states && Object.keys(node.states).length > 0) ||
    (node.data_styles && node.data_styles.length > 0) ||
    (node.dynamic_styles && Object.keys(node.dynamic_styles).length > 0) ||
    (node.dynamic_dark_styles && Object.keys(node.dynamic_dark_styles).length > 0) ||
    (node.dynamic_states && Object.keys(node.dynamic_states).length > 0)
  ) {
    return true;
  }
  if (node.tag === "Svg") {
    for (const k of Object.keys(node.props)) {
      if (!COMPACT_SVG_PROPS.has(k)) return true;
    }
    if (node.dark?.props) {
      for (const k of Object.keys(node.dark.props)) {
        if (k !== "color" && k !== "opacity") return true;
      }
    }
    return false;
  }
  // Image
  if (node.dark?.props && Object.keys(node.dark.props).length > 0) return true;
  for (const k of Object.keys(node.props)) {
    if (!COMPACT_IMG_PROPS.has(k)) return true;
  }
  return false;
}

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
  if (usesInlineInteractivityBuilder(node)) weight += INLINE_INTERACTIVITY_WEIGHT_BONUS;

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

export interface OutlinerParamSpec {
  ident: string;
  callArg: string;
  decl?: string;
}

export interface OutlinedGpuiHelper {
  fnName: string;
  returnType: OutlinedGpuiReturnType;
  hoistPool: ViewHoistPool;
  body: string;
  usedIdents: ReadonlySet<string>;
}

function makeHoistRoot(target: IrNode | readonly IrChild[]): IrNode {
  if (Array.isArray(target)) {
    return { tag: "Column", props: {}, children: [...target] };
  }
  return target as IrNode;
}

/** Collects all Rust identifier tokens in `code` (conservative: never misses a referenced param). */
export function collectReferencedRustIdents(code: string): Set<string> {
  return new Set(code.match(/[A-Za-z_][A-Za-z0-9_]*/g) ?? []);
}

function extractParamIdent(declLine: string): string {
  const trimmed = declLine.trim();
  const colonIdx = trimmed.indexOf(":");
  if (colonIdx === -1) return trimmed;
  return trimmed
    .slice(0, colonIdx)
    .replace(/^mut\s+/, "")
    .trim();
}

/**
 * Collects private `#[inline(never)] fn __draki_view_sub_<scope>_<N>(...)` helpers
 * for a single view unit, eliding unused parameters per helper to shrink both
 * function signatures and call sites. Inside `<For>` / `<Table>` scopes where loop
 * variables are in scope, falls back to `__draki_outline(|| -> R { ... })`.
 */
export class GpuiViewOutliner {
  private readonly scope: string;
  private readonly paramSpecs: readonly OutlinerParamSpec[];
  public readonly helpers: OutlinedGpuiHelper[] = [];
  public needsClosureHelper = false;
  public readonly weightCache = new WeakMap<IrNode, number>();
  public readonly slotCache = new WeakMap<IrNode, boolean>();

  constructor(scope: string, callArgsOrSpecs: string | readonly OutlinerParamSpec[]) {
    this.scope = scope;
    if (typeof callArgsOrSpecs === "string") {
      this.paramSpecs = callArgsOrSpecs
        .split(",")
        .map((s) => s.trim())
        .filter((s) => s.length > 0)
        .map((ident) => ({ ident, callArg: ident }));
    } else {
      this.paramSpecs = callArgsOrSpecs;
    }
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
        usedIdents: new Set(),
      };
      this.helpers.push(placeholder);
      const subCtx: EmitViewContext = {
        ...ctx,
        hoistPool: subHoistPool,
        inlineChainDepth: 0,
      };
      const body = emitBody(subCtx);
      const hoistLets = subHoistPool.emitLetStatements("    ");
      const fullCode = hoistLets.length > 0 ? `${hoistLets.join("\n")}\n${body}` : body;
      const usedIdents = collectReferencedRustIdents(fullCode);
      placeholder.body = body;
      placeholder.usedIdents = usedIdents;

      const keptArgs = this.paramSpecs
        .filter((p) => usedIdents.has(p.ident))
        .map((p) => p.callArg);
      return `${fnName}(${keptArgs.join(", ")})`;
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

  /** Emits all collected `#[inline(never)]` helper functions with unused parameters elided. */
  public materializeHelperFns(fnParams: readonly string[]): string[] {
    const declByIdent = new Map<string, string>();
    for (const spec of this.paramSpecs) {
      if (spec.decl) declByIdent.set(spec.ident, spec.decl);
    }
    for (const line of fnParams) {
      declByIdent.set(extractParamIdent(line), line);
    }
    return this.helpers.map((h) => {
      const keptDecls = this.paramSpecs
        .filter((p) => h.usedIdents.has(p.ident))
        .map((p) => declByIdent.get(p.ident))
        .filter((d): d is string => Boolean(d));
      const hoistLines = h.hoistPool.emitLetStatements("    ");
      const sigLine =
        keptDecls.length === 0
          ? `fn ${h.fnName}() -> ${h.returnType} {`
          : [`fn ${h.fnName}(`, ...keptDecls, `) -> ${h.returnType} {`].join("\n");
      return [
        "#[inline(never)]",
        ...(keptDecls.length > 0 ? ["#[allow(unused_variables)]"] : []),
        sigLine,
        ...hoistLines,
        `    ${h.body}`,
        "}",
      ].join("\n");
    });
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
