import type { IrChild, IrDocument, IrNode, RustContractSpec } from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import { createViewHoistPool, type ViewHoistPool } from "./hoist.ts";

/**
 * Debug-mode (`opt-level = 0`) stack-frame outlining thresholds for Iced.
 *
 * In Rust Debug builds, LLVM does not overlap stack slots across `if/else` arms
 * or sibling widget builder chains within a single function. Tuned budgets keep
 * every function's Debug stack frame strictly bounded (`< 32-48 KiB`, well under
 * 64 KiB) while coalescing small leaf and sibling subtrees to slash outlined
 * micro-function boilerplate by 3x-10x.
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

/** Shortcut chunking thresholds for `App::match_shortcut`. */
export const SHORTCUT_OUTLINE_THRESHOLD = 16;
export const SHORTCUT_OUTLINE_CHUNK_SIZE = 12;

/**
 * Tokio-style threshold for boxing generated `PageState` / `LayoutStates` /
 * `BoundaryStates` payloads (`Box<State>`) so large page/layout state structs
 * never inflate `App` or `PageState::from_route` stack frames in Debug builds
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

const HEAVY_CONTROL_TAGS: ReadonlySet<string> = new Set([
  "Button",
  "Link",
  "Input",
  "TextEditor",
  "Select",
  "ComboBox",
  "Slider",
  "VerticalSlider",
  "ScrollArea",
  "Motion",
  "Markdown",
  "RichText",
  "Chart",
  "Lottie",
  "Tooltip",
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

export type OutlinedIcedReturnKind = "element" | "vec" | "option";

export interface OutlinerParamSpec {
  ident: string;
  callArg: string;
  decl?: string;
}

export interface OutlinedIcedHelper {
  fnName: string;
  returnKind: OutlinedIcedReturnKind;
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

function formatIcedReturnType(kind: OutlinedIcedReturnKind, elementMsgType: string): string {
  const el = `iced::Element<'a, ${elementMsgType}>`;
  if (kind === "vec") return `Vec<${el}>`;
  if (kind === "option") return `Option<${el}>`;
  return el;
}

function formatIcedClosureReturnType(kind: OutlinedIcedReturnKind): string {
  if (kind === "vec") return "Vec<iced::Element<'a, _>>";
  if (kind === "option") return "Option<iced::Element<'a, _>>";
  return "iced::Element<'a, _>";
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
 * Collects private `#[inline(never)] fn __draki_view_sub_<scope>_<N><'a>(...)`
 * helpers for a single Iced view unit, eliding unused parameters per helper.
 * Inside `<For>` / `<Table>` scopes where loop variables are in scope, falls back
 * to `__draki_outline(|| -> ... { ... })`.
 */
export class IcedViewOutliner {
  private readonly scope: string;
  private readonly paramSpecs: readonly OutlinerParamSpec[];
  public readonly helpers: OutlinedIcedHelper[] = [];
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
      !ctx.inLocalScope &&
      (ctx.loopIndexVars?.length ?? 0) === 0 &&
      (ctx.loopVars?.size ?? 0) === 0
    );
  }

  public outlineExpr(
    ctx: EmitViewContext,
    returnKind: OutlinedIcedReturnKind,
    hoistTarget: IrNode | readonly IrChild[],
    hasSlot: boolean,
    emitBody: (subCtx: EmitViewContext) => string,
  ): string {
    if (this.canOutlineTopLevel(ctx, hasSlot)) {
      const idx = this.helpers.length;
      const fnName = `__draki_view_sub_${this.scope}_${idx}`;
      const subHoistPool = createViewHoistPool(makeHoistRoot(hoistTarget));
      const placeholder: OutlinedIcedHelper = {
        fnName,
        returnKind,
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

    this.needsClosureHelper = true;
    const subCtx: EmitViewContext = {
      ...ctx,
      inlineChainDepth: 0,
    };
    const body = emitBody(subCtx);
    return `__draki_outline(|| -> ${formatIcedClosureReturnType(returnKind)} { ${body} })`;
  }

  /** Emits all collected `#[inline(never)]` helper functions once the unit's message type is finalized. */
  public materializeHelperFns(
    fnParams: readonly string[],
    elementMsgType: string,
  ): string[] {
    const declByIdent = new Map<string, string>();
    for (const spec of this.paramSpecs) {
      if (spec.decl) declByIdent.set(spec.ident, spec.decl);
    }
    for (const line of fnParams) {
      declByIdent.set(extractParamIdent(line), line);
    }
    return this.helpers.map((h) => {
      const retType = formatIcedReturnType(h.returnKind, elementMsgType);
      const keptDecls = this.paramSpecs
        .filter((p) => h.usedIdents.has(p.ident))
        .map((p) => declByIdent.get(p.ident))
        .filter((d): d is string => Boolean(d));
      const hoistLines = h.hoistPool.emitLetStatements("    ");
      const sigLine =
        keptDecls.length === 0
          ? `fn ${h.fnName}<'a>() -> ${retType} {`
          : [`fn ${h.fnName}<'a>(`, ...keptDecls, `) -> ${retType} {`].join("\n");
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
export function emitIcedOutlineClosureHelper(): string[] {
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
