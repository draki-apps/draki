import type { IrExpr, IrNode, LocalStateOp } from "@draki/core";
import { exprUsesLoopIndex, exprUsesLoopItem, exprUsesOpVar } from "./expr.ts";

export interface HoistedBinding {
  name: string;
  init: string;
}

type HoistableExpr = Extract<IrExpr, { kind: "method_call" | "op_call" }>;

function hoistKey(expr: HoistableExpr): string {
  return JSON.stringify(expr);
}

/**
 * CSE hoisting pool: repeated non-loop `method_call` and `draki_ops` (`op_call`)
 * expressions within a single view function are emitted once as `let __draki_cN = ...;`.
 * Loop-invariant expressions evaluated unconditionally inside a `<For>` body are hoisted
 * before the loop even when used only once (evaluated once instead of once per item).
 */
export class ViewHoistPool {
  private readonly eligibleKeys: Set<string>;
  private readonly ownedKeys: Set<string>;
  private readonly keyToVar = new Map<string, string>();
  private readonly borrowedFilterVars = new Map<string, { localBorrow: boolean }>();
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

  public isReadOnlyEligible(expr: HoistableExpr): boolean {
    return this.isEligible(expr) && !this.ownedKeys.has(hoistKey(expr));
  }

  public lookup(expr: HoistableExpr): string | undefined {
    return this.keyToVar.get(hoistKey(expr));
  }

  public intern(
    expr: HoistableExpr,
    buildInit: () => string,
    borrowedFilter?: { localBorrow: boolean },
  ): string {
    const key = hoistKey(expr);
    const existing = this.keyToVar.get(key);
    if (existing) return existing;
    const init = buildInit();
    const name = `__draki_c${this.bindings.length}`;
    this.bindings.push({ name, init });
    this.keyToVar.set(key, name);
    if (borrowedFilter) {
      this.borrowedFilterVars.set(name, borrowedFilter);
    }
    return name;
  }

  public isHoistedIdent(code: string): boolean {
    return /^__draki_c\d+$/.test(code);
  }

  public isBorrowedFilterIdent(code: string): boolean {
    return this.borrowedFilterVars.has(code);
  }

  public isLocalBorrowFilterIdent(code: string): boolean {
    return this.borrowedFilterVars.get(code)?.localBorrow ?? false;
  }

  public emitLetStatements(indent: string): string[] {
    return this.bindings.map((b) => `${indent}let ${b.name} = ${b.init};`);
  }
}

const READ_ONLY_LIST_ARG_OPS: ReadonlySet<string> = new Set([
  "len",
  "is_empty",
  "any",
  "all",
  "count",
]);

const BOOL_LIST_COERCE_OPS: ReadonlySet<string> = new Set(["not", "and", "or"]);

function isListCoerceExpr(expr: IrExpr): boolean {
  return (
    (expr.kind === "op_call" && (Boolean(expr.is_list) || expr.op === "filter")) ||
    (expr.kind === "method_call" && Boolean(expr.is_list))
  );
}

export function createViewHoistPool(root: IrNode): ViewHoistPool {
  const counts = new Map<string, number>();
  const unconditionalKeys = new Set<string>();
  const ownedKeys = new Set<string>();
  /** Loop-invariant keys evaluated unconditionally in a `<For>` body render position. */
  const loopInvariantKeys = new Set<string>();

  function isLoopInvariant(expr: HoistableExpr): boolean {
    return !exprUsesLoopItem(expr) && !exprUsesLoopIndex(expr) && !exprUsesOpVar(expr);
  }

  function record(expr: HoistableExpr, guarded: boolean, readOnly: boolean, inLoop: boolean): void {
    const key = hoistKey(expr);
    counts.set(key, (counts.get(key) ?? 0) + 1);
    if (!guarded) {
      unconditionalKeys.add(key);
      if (inLoop) loopInvariantKeys.add(key);
    }
    if (!readOnly) ownedKeys.add(key);
  }

  /**
   * `inLoop`: the expression is evaluated once per item of an enclosing `<For>` in a render
   * (non-closure) position. Sub-expressions of a loop-invariant expression are evaluated only
   * inside its hoisted initializer, so they are visited with `inLoop = false`.
   */
  function visitExpr(expr: IrExpr, guarded: boolean, readOnly = false, inLoop = false): void {
    switch (expr.kind) {
      case "method_call": {
        const invariant = isLoopInvariant(expr);
        const argsInLoop = inLoop && !invariant;
        for (const a of expr.args) visitExpr(a, guarded, false, argsInLoop);
        if (invariant) record(expr, guarded, readOnly, inLoop);
        break;
      }
      case "op_call": {
        const invariant = isLoopInvariant(expr);
        const argsInLoop = inLoop && !invariant;
        if (READ_ONLY_LIST_ARG_OPS.has(expr.op)) {
          for (let i = 0; i < expr.args.length; i++) {
            visitExpr(expr.args[i]!, guarded, i === 0, argsInLoop);
          }
        } else if (expr.op === "filter") {
          for (let i = 0; i < expr.args.length; i++) {
            visitExpr(expr.args[i]!, guarded, i === 0 ? readOnly : false, argsInLoop);
          }
        } else if (BOOL_LIST_COERCE_OPS.has(expr.op)) {
          for (const a of expr.args) {
            visitExpr(a, guarded, isListCoerceExpr(a), argsInLoop);
          }
        } else {
          for (const a of expr.args) visitExpr(a, guarded, false, argsInLoop);
        }
        if (invariant) record(expr, guarded, readOnly, inLoop);
        break;
      }
      case "state":
        if (expr.key_expr) visitExpr(expr.key_expr, guarded, false, inLoop);
        break;
      case "literal_struct":
        for (const v of Object.values(expr.fields)) visitExpr(v, guarded, false, inLoop);
        break;
      case "literal_struct_list":
        for (const row of expr.items) {
          for (const v of Object.values(row)) visitExpr(v, guarded, false, inLoop);
        }
        break;
      case "op_lambda":
        visitExpr(expr.body, guarded, false, inLoop);
        break;
      default:
        break;
    }
  }

  function visitLocalOp(op: LocalStateOp, guarded: boolean): void {
    if ("key_expr" in op && op.key_expr) visitExpr(op.key_expr, guarded, false);
    if (op.op === "push_from" && op.source_key_expr) visitExpr(op.source_key_expr, guarded, false);
    if (op.op === "remove_at" && op.index_expr) visitExpr(op.index_expr, guarded, false);
    if (op.op === "set_expr") visitExpr(op.expr, guarded, false);
    if (op.op === "set_struct") visitExpr(op.value, guarded, false);
    if (op.op === "set_struct_field") visitExpr(op.value, guarded, false);
    if (op.op === "push_struct") {
      for (const v of Object.values(op.fields)) visitExpr(v, guarded, false);
    }
    if (op.op === "update_struct_at") {
      visitExpr(op.index, guarded, false);
      for (const v of Object.values(op.fields)) visitExpr(v, guarded, false);
      if (op.nested_fields) {
        for (const nf of op.nested_fields) visitExpr(nf.value, guarded, false);
      }
    }
    if (op.op === "toggle_struct_at") visitExpr(op.index, guarded, false);
    if (op.op === "clipboard_write" && op.value.kind === "state" && op.value.key_expr) {
      visitExpr(op.value.key_expr, guarded, false);
    }
    if (op.op === "clipboard_read" && op.target_key_expr) {
      visitExpr(op.target_key_expr, guarded, false);
    }
    if (op.op === "plugin_effect") {
      for (const a of op.args) {
        if (a.kind === "state" && a.key_expr) visitExpr(a.key_expr, guarded, false);
      }
      if (op.target_key_expr) visitExpr(op.target_key_expr, guarded, false);
    }
  }

  /**
   * `inLoop`: `n` is rendered once per item of an enclosing `<For>`. Only plain render
   * positions propagate it (props, attrs, styles, children); action closures, node-valued
   * props (tooltips, popovers, fallbacks) and table / chart / pane specs reset it, since they
   * may be emitted inside closures or evaluated lazily.
   */
  function visitNode(n: IrNode, guarded: boolean, inLoop = false): void {
    const isShow = n.tag === "Show";
    const isFor = n.tag === "For";
    for (const [k, val] of Object.entries(n.props)) {
      const propGuarded = isShow && k === "fallback" ? true : guarded;
      if (val.kind === "expr") {
        const propReadOnly =
          (isFor && k === "each") ||
          (isShow && k === "when" && isListCoerceExpr(val.expr));
        visitExpr(val.expr, propGuarded, propReadOnly, inLoop);
      } else if (val.kind === "state") {
        if (val.key_expr) visitExpr(val.key_expr, propGuarded, false, inLoop);
      } else if (val.kind === "node") {
        visitNode(val.node, propGuarded);
      } else if (val.kind === "contract_action") {
        if (val.args) {
          for (const a of val.args) visitExpr(a, propGuarded, false);
        }
      } else if (val.kind === "local_action") {
        for (const op of val.ops) visitLocalOp(op, propGuarded);
      } else if (val.kind === "local_setter") {
        if (val.key_expr) visitExpr(val.key_expr, propGuarded, false);
      } else if (val.kind === "combined_action") {
        for (const act of val.actions) {
          if (act.kind === "contract_action" && act.args) {
            for (const a of act.args) visitExpr(a, propGuarded, false);
          } else if (act.kind === "local_action") {
            for (const op of act.ops) visitLocalOp(op, propGuarded);
          }
        }
      } else if (val.kind === "chart_spec") {
        if (val.data_expr) visitExpr(val.data_expr, propGuarded, false);
        if (val.labels_expr) visitExpr(val.labels_expr, propGuarded, false);
        for (const s of val.series) {
          if (s.values_expr) visitExpr(s.values_expr, propGuarded, false);
          if (s.x_values_expr) visitExpr(s.x_values_expr, propGuarded, false);
          if (s.size_values_expr) visitExpr(s.size_values_expr, propGuarded, false);
        }
      } else if (val.kind === "table_spec") {
        for (const col of val.columns) {
          if (col.header_node) visitNode(col.header_node, propGuarded);
          if (col.cell) visitNode(col.cell, propGuarded);
          if (col.static_cells) {
            for (const c of col.static_cells) visitNode(c, propGuarded);
          }
        }
      } else if (val.kind === "pane_grid_spec") {
        for (const pane of val.panes) visitNode(pane.body, propGuarded);
      }
    }
    const dataStyleAttrKeys = n.data_styles
      ? new Set(n.data_styles.map((rule) => `data-${rule.attr}`))
      : undefined;
    if (n.attrs) {
      for (const [k, val] of Object.entries(n.attrs)) {
        if (k in n.props || dataStyleAttrKeys?.has(k)) continue;
        if (val.kind === "expr") visitExpr(val.expr, guarded, false, inLoop);
        else if (val.kind === "state" && val.key_expr) {
          visitExpr(val.key_expr, guarded, false, inLoop);
        }
      }
    }
    if (n.data_styles) {
      for (const rule of n.data_styles) {
        if (rule.cond.kind === "expr") {
          visitExpr(rule.cond.expr, guarded, isListCoerceExpr(rule.cond.expr), inLoop);
        } else if (rule.cond.kind === "state" && rule.cond.key_expr) {
          visitExpr(rule.cond.key_expr, guarded, false, inLoop);
        }
      }
    }
    if (n.dynamic_styles) {
      for (const val of Object.values(n.dynamic_styles)) {
        if (val.kind === "expr") visitExpr(val.expr, guarded, false, inLoop);
        else if (val.kind === "state" && val.key_expr) {
          visitExpr(val.key_expr, guarded, false, inLoop);
        }
      }
    }
    if (n.dynamic_dark_styles) {
      for (const val of Object.values(n.dynamic_dark_styles)) {
        if (val.kind === "expr") visitExpr(val.expr, guarded, false, inLoop);
        else if (val.kind === "state" && val.key_expr) {
          visitExpr(val.key_expr, guarded, false, inLoop);
        }
      }
    }
    if (n.dynamic_states) {
      for (const stateMap of Object.values(n.dynamic_states)) {
        if (!stateMap) continue;
        for (const val of Object.values(stateMap)) {
          if (val.kind === "expr") visitExpr(val.expr, guarded, false, inLoop);
          else if (val.kind === "state" && val.key_expr) {
            visitExpr(val.key_expr, guarded, false, inLoop);
          }
        }
      }
    }
    const childGuarded = guarded || isShow;
    const childInLoop = inLoop || isFor;
    for (const child of n.children) {
      if (child.kind === "expr") visitExpr(child.expr, childGuarded, false, childInLoop);
      else if (child.kind === "state" && child.key_expr) {
        visitExpr(child.key_expr, childGuarded, false, childInLoop);
      } else if (child.kind === "node") visitNode(child.node, childGuarded, childInLoop);
    }
  }

  visitNode(root, false);

  const eligible = new Set<string>();
  for (const [key, count] of counts.entries()) {
    if ((count >= 2 && unconditionalKeys.has(key)) || loopInvariantKeys.has(key)) {
      eligible.add(key);
    }
  }
  return new ViewHoistPool(eligible, ownedKeys);
}
