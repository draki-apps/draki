import type { IrExpr, IrNode, IrValue, LocalStateOp } from "@draki/core";
import { exprUsesLoopIndex, exprUsesLoopItem, exprUsesOpVar } from "./expr.ts";

export interface HoistedBinding {
  name: string;
  init: string;
}

type HoistableExpr = Extract<IrExpr, { kind: "method_call" | "op_call" }>;

/** Metadata recorded for a hoisted `draki_ops::filter_ref` (`Vec<&'a T>`) binding. */
export interface BorrowedFilterMeta {
  /**
   * True when the borrowed elements point into a view-local owned binding
   * (e.g. `filter_ref(&__draki_c0, ...)`), so loop items must be cloned before
   * escaping into the returned `Element<'a>`.
   */
  localBorrow: boolean;
}

/** Ops whose first argument is only read (never moved / cloned into the result). */
const READ_ONLY_ARG0_OPS: ReadonlySet<string> = new Set([
  "len",
  "is_empty",
  "any",
  "all",
  "count",
]);

/** Ops whose every argument is emitted through boolean coercion (`emitIrBoolExpr`). */
const BOOL_ARG_OPS: ReadonlySet<string> = new Set(["not", "and", "or"]);

/** List-returning `draki_ops` operators (truthy when non-empty). */
const LIST_RETURN_OPS: ReadonlySet<string> = new Set(["filter", "map", "reverse"]);

function hoistKey(expr: HoistableExpr): string {
  return JSON.stringify(expr);
}

function isListExpr(expr: IrExpr): boolean {
  if (expr.kind === "method_call") return expr.is_list === true;
  if (expr.kind === "op_call") return expr.is_list === true || LIST_RETURN_OPS.has(expr.op);
  return false;
}

/**
 * Tracks repeated non-loop contract getter (`method_call`) and `draki_ops` (`op_call`)
 * expressions within a single view function so each identical computation runs once
 * per `view()` via hoisted `let __draki_cN = ...;` bindings.
 *
 * Also tracks which hoistable keys ever appear in an *owned* position (`ownedKeys`).
 * A `filter` whose every occurrence is read-only (`<For each>`, `len`, `is_empty`,
 * `any`/`all`/`count`, boolean truthiness, or the source of another read-only
 * `filter`) may be hoisted as a borrowed `draki_ops::filter_ref` (`Vec<&'a T>`).
 */
export class ViewHoistPool {
  private readonly eligibleKeys: Set<string>;
  private readonly ownedKeys: Set<string>;
  private readonly keyToVar = new Map<string, string>();
  private readonly borrowedFilters = new Map<string, BorrowedFilterMeta>();
  public readonly bindings: HoistedBinding[] = [];

  constructor(eligibleKeys: Set<string>, ownedKeys: Set<string> = new Set()) {
    this.eligibleKeys = eligibleKeys;
    this.ownedKeys = ownedKeys;
  }

  public isEligible(expr: HoistableExpr): boolean {
    if (exprUsesLoopItem(expr) || exprUsesLoopIndex(expr) || exprUsesOpVar(expr)) {
      return false;
    }
    return this.eligibleKeys.has(hoistKey(expr));
  }

  /** True when no occurrence of `expr` in this view sits in an owned position. */
  public isReadOnlyEligible(expr: HoistableExpr): boolean {
    return !this.ownedKeys.has(hoistKey(expr));
  }

  /** Returns the hoisted binding name for `expr` if it was already interned. */
  public lookup(expr: HoistableExpr): string | undefined {
    return this.keyToVar.get(hoistKey(expr));
  }

  public intern(
    expr: HoistableExpr,
    buildInit: () => string,
    borrowedFilter?: BorrowedFilterMeta,
  ): string {
    const key = hoistKey(expr);
    const existing = this.keyToVar.get(key);
    if (existing) return existing;
    const init = buildInit();
    // `buildInit` may intern nested expressions first; claim the next free index now.
    const name = `__draki_c${this.bindings.length}`;
    this.bindings.push({ name, init });
    this.keyToVar.set(key, name);
    if (borrowedFilter) this.borrowedFilters.set(name, { ...borrowedFilter });
    return name;
  }

  public isHoistedIdent(code: string): boolean {
    return /^__draki_c\d+$/.test(code);
  }

  /** True when `code` names a hoisted borrowed `Vec<&'a T>` (`filter_ref`) binding. */
  public isBorrowedFilterIdent(code: string): boolean {
    return this.borrowedFilters.has(code);
  }

  /** True when `code` is a hoisted borrowed filter whose elements borrow a view-local. */
  public isLocalBorrowFilterIdent(code: string): boolean {
    return this.borrowedFilters.get(code)?.localBorrow === true;
  }

  public emitLetStatements(indent: string): string[] {
    return this.bindings.map((b) => `${indent}let ${b.name} = ${b.init};`);
  }
}

export function createViewHoistPool(root: IrNode): ViewHoistPool {
  const counts = new Map<string, number>();
  const unconditionalKeys = new Set<string>();
  const ownedKeys = new Set<string>();
  /** Loop-invariant expressions used unconditionally inside `<For>` bodies (hoisted even at count 1). */
  const loopInvariantKeys = new Set<string>();

  function isLoopInvariant(expr: HoistableExpr): boolean {
    return !exprUsesLoopItem(expr) && !exprUsesLoopIndex(expr) && !exprUsesOpVar(expr);
  }

  function isZeroAllocStrSource(arg: IrExpr): boolean {
    return (
      arg.kind === "literal_string" ||
      arg.kind === "state" ||
      arg.kind === "param" ||
      arg.kind === "route_pathname" ||
      arg.kind === "route_hash" ||
      arg.kind === "route_query" ||
      arg.kind === "route_error_message" ||
      arg.kind === "theme_name" ||
      isZeroAllocBorrowedStrOp(arg)
    );
  }

  /**
   * `str_trim` / `select_str` over view-lifetime places or literals emit as zero-allocation
   * borrowed `&'a str` slices; hoisting them into an owned `let __draki_cN: String` would
   * introduce heap allocations and prevent `'a` borrowing in `text(...)` / `span(...)`.
   */
  function isZeroAllocBorrowedStrOp(expr: IrExpr): boolean {
    if (expr.kind !== "op_call") return false;
    if (expr.op === "str_trim" && expr.args.length === 1) {
      return isZeroAllocStrSource(expr.args[0]!);
    }
    if (expr.op === "select_str" && expr.args.length === 3) {
      return isZeroAllocStrSource(expr.args[1]!) && isZeroAllocStrSource(expr.args[2]!);
    }
    return false;
  }

  /**
   * `inLoop`: evaluated once per item of an enclosing `<For>` in a render (non-closure)
   * position. Sub-expressions of a loop-invariant expression are evaluated only inside its
   * hoisted initializer, so they are visited with `inLoop = false`.
   */
  function visitExpr(expr: IrExpr, guarded: boolean, readOnly: boolean, inLoop = false): void {
    switch (expr.kind) {
      case "state":
        if (expr.key_expr) visitExpr(expr.key_expr, guarded, false, inLoop);
        break;
      case "method_call":
      case "op_call": {
        const invariant = isLoopInvariant(expr);
        const argsInLoop = inLoop && !invariant;
        expr.args.forEach((a, idx) => {
          let argReadOnly = false;
          if (expr.kind === "op_call") {
            if (idx === 0 && READ_ONLY_ARG0_OPS.has(expr.op)) argReadOnly = true;
            else if (idx === 0 && expr.op === "filter") argReadOnly = readOnly;
            else if (BOOL_ARG_OPS.has(expr.op)) argReadOnly = isListExpr(a);
          }
          visitExpr(a, guarded, argReadOnly, argsInLoop);
        });
        if (invariant && !isZeroAllocBorrowedStrOp(expr)) {
          const key = hoistKey(expr);
          counts.set(key, (counts.get(key) ?? 0) + 1);
          if (!guarded) unconditionalKeys.add(key);
          if (inLoop && !guarded) loopInvariantKeys.add(key);
          if (!readOnly) ownedKeys.add(key);
        }
        break;
      }
      case "op_lambda":
        visitExpr(expr.body, guarded, false, inLoop);
        break;
      case "literal_struct":
        for (const v of Object.values(expr.fields)) visitExpr(v, guarded, false, inLoop);
        break;
      case "literal_struct_list":
        for (const row of expr.items) {
          for (const v of Object.values(row)) visitExpr(v, guarded, false, inLoop);
        }
        break;
      default:
        break;
    }
  }

  function visitOwnedExpr(expr: IrExpr, guarded: boolean, inLoop = false): void {
    visitExpr(expr, guarded, false, inLoop);
  }

  function visitLocalOp(op: LocalStateOp, guarded: boolean): void {
    if ("key_expr" in op && op.key_expr) visitOwnedExpr(op.key_expr, guarded);
    if (op.op === "push_from" && op.source_key_expr) visitOwnedExpr(op.source_key_expr, guarded);
    if (op.op === "set_expr") visitOwnedExpr(op.expr, guarded);
    if (op.op === "remove_at" && op.index_expr) visitOwnedExpr(op.index_expr, guarded);
    if (op.op === "set_struct") visitOwnedExpr(op.value, guarded);
    if (op.op === "set_struct_field") visitOwnedExpr(op.value, guarded);
    if (op.op === "push_struct") {
      for (const v of Object.values(op.fields)) visitOwnedExpr(v, guarded);
    }
    if (op.op === "update_struct_at") {
      visitOwnedExpr(op.index, guarded);
      for (const v of Object.values(op.fields)) visitOwnedExpr(v, guarded);
      for (const nf of op.nested_fields ?? []) visitOwnedExpr(nf.value, guarded);
    }
    if (op.op === "toggle_struct_at") visitOwnedExpr(op.index, guarded);
    if (op.op === "clipboard_write" && op.value.kind === "state" && op.value.key_expr) {
      visitOwnedExpr(op.value.key_expr, guarded);
    }
    if (op.op === "clipboard_read" && op.target_key_expr) {
      visitOwnedExpr(op.target_key_expr, guarded);
    }
    if (op.op === "plugin_effect") {
      for (const a of op.args) {
        if (a.kind === "state" && a.key_expr) visitOwnedExpr(a.key_expr, guarded);
      }
      if (op.target_key_expr) visitOwnedExpr(op.target_key_expr, guarded);
    }
  }

  /**
   * `readOnly` marks a read-only *position* (`<For each>`, `<Show when>`, data-style
   * conditions). Only list-valued expressions (and `<For each>` sources) actually
   * benefit; everything else is visited as owned.
   */
  function visitValue(val: IrValue, guarded: boolean, readOnly = false, inLoop = false): void {
    if (val.kind === "expr") {
      visitExpr(val.expr, guarded, readOnly, inLoop);
    } else if (val.kind === "state") {
      if (val.key_expr) visitOwnedExpr(val.key_expr, guarded, inLoop);
    } else if (val.kind === "local_setter") {
      if (val.key_expr) visitOwnedExpr(val.key_expr, guarded);
    } else if (val.kind === "node") {
      visitNode(val.node, guarded);
    } else if (val.kind === "local_action") {
      for (const op of val.ops) visitLocalOp(op, guarded);
    } else if (val.kind === "contract_action") {
      if (val.args) {
        for (const a of val.args) visitOwnedExpr(a, guarded);
      }
    } else if (val.kind === "combined_action") {
      for (const act of val.actions) {
        if (act.kind === "contract_action" && act.args) {
          for (const a of act.args) visitOwnedExpr(a, guarded);
        } else if (act.kind === "local_action") {
          for (const op of act.ops) visitLocalOp(op, guarded);
        }
      }
    } else if (val.kind === "chart_spec") {
      if (val.data_expr) visitOwnedExpr(val.data_expr, guarded);
      if (val.labels_expr) visitOwnedExpr(val.labels_expr, guarded);
      for (const s of val.series) {
        if (s.values_expr) visitOwnedExpr(s.values_expr, guarded);
        if (s.x_values_expr) visitOwnedExpr(s.x_values_expr, guarded);
        if (s.size_values_expr) visitOwnedExpr(s.size_values_expr, guarded);
      }
    } else if (val.kind === "table_spec") {
      for (const col of val.columns) {
        if (col.header_node) visitNode(col.header_node, guarded);
        if (col.cell) visitNode(col.cell, guarded);
        if (col.static_cells) {
          for (const c of col.static_cells) visitNode(c, guarded);
        }
      }
    } else if (val.kind === "pane_grid_spec") {
      for (const pane of val.panes) visitNode(pane.body, guarded);
    }
  }

  /** Boolean-coerced position: only `is_list` expressions are read there. */
  function visitBoolValue(val: IrValue, guarded: boolean, inLoop = false): void {
    visitValue(val, guarded, val.kind === "expr" && isListExpr(val.expr), inLoop);
  }

  function visitNode(n: IrNode, guarded: boolean, inLoop = false): void {
    const isShow = n.tag === "Show";
    const isFor = n.tag === "For";
    for (const [k, val] of Object.entries(n.props)) {
      const propGuarded = isShow && k === "fallback" ? true : guarded;
      if (isFor && k === "each") visitValue(val, propGuarded, true, inLoop);
      else if (isShow && k === "when") visitBoolValue(val, propGuarded, inLoop);
      else visitValue(val, propGuarded, false, inLoop);
    }
    const dataStyleAttrKeys = n.data_styles
      ? new Set(n.data_styles.map((rule) => `data-${rule.attr}`))
      : undefined;
    if (n.attrs) {
      for (const [k, val] of Object.entries(n.attrs)) {
        if (k in n.props || dataStyleAttrKeys?.has(k)) continue;
        visitValue(val, guarded, false, inLoop);
      }
    }
    if (n.data_styles) {
      for (const rule of n.data_styles) {
        visitBoolValue(rule.cond, guarded, inLoop);
      }
    }
    if (n.dynamic_styles) {
      for (const val of Object.values(n.dynamic_styles)) {
        visitValue(val, guarded, false, inLoop);
      }
    }
    if (n.dynamic_states) {
      for (const stateMap of Object.values(n.dynamic_states)) {
        if (!stateMap) continue;
        for (const val of Object.values(stateMap)) visitValue(val, guarded, false, inLoop);
      }
    }
    if (n.dynamic_dark_styles) {
      for (const val of Object.values(n.dynamic_dark_styles)) {
        visitValue(val, guarded, false, inLoop);
      }
    }
    const childGuarded = guarded || isShow;
    const childInLoop = inLoop || isFor;
    for (const child of n.children) {
      if (child.kind === "expr") visitOwnedExpr(child.expr, childGuarded, childInLoop);
      else if (child.kind === "state" && child.key_expr) {
        visitOwnedExpr(child.key_expr, childGuarded, childInLoop);
      } else if (child.kind === "node") visitNode(child.node, childGuarded, childInLoop);
    }
  }

  visitNode(root, false);

  const eligible = new Set<string>();
  for (const [key, count] of counts.entries()) {
    if (count >= 2 && unconditionalKeys.has(key)) eligible.add(key);
  }
  for (const key of loopInvariantKeys) eligible.add(key);
  return new ViewHoistPool(eligible, ownedKeys);
}
