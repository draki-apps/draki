import type { EffectArgExpr, IrExpr, IrNode, LocalStateOp } from "@draki/core";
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
 */
export class ViewHoistPool {
  private readonly eligibleKeys: Set<string>;
  private readonly keyToVar = new Map<string, string>();
  public readonly bindings: HoistedBinding[] = [];

  constructor(eligibleKeys: Set<string>) {
    this.eligibleKeys = eligibleKeys;
  }

  public isEligible(expr: HoistableExpr): boolean {
    if (exprUsesLoopItem(expr) || exprUsesLoopIndex(expr) || exprUsesOpVar(expr)) {
      return false;
    }
    return this.eligibleKeys.has(hoistKey(expr));
  }

  public intern(expr: HoistableExpr, buildInit: () => string): string {
    const key = hoistKey(expr);
    const existing = this.keyToVar.get(key);
    if (existing) return existing;
    const init = buildInit();
    const name = `__draki_c${this.bindings.length}`;
    this.bindings.push({ name, init });
    this.keyToVar.set(key, name);
    return name;
  }

  public isHoistedIdent(code: string): boolean {
    return /^__draki_c\d+$/.test(code);
  }

  public emitLetStatements(indent: string): string[] {
    return this.bindings.map((b) => `${indent}let ${b.name} = ${b.init};`);
  }
}

export function createViewHoistPool(root: IrNode): ViewHoistPool {
  const counts = new Map<string, number>();
  const unconditionalKeys = new Set<string>();

  function visitExpr(expr: IrExpr, guarded: boolean): void {
    switch (expr.kind) {
      case "state":
        if (expr.key_expr) visitExpr(expr.key_expr, guarded);
        break;
      case "method_call":
      case "op_call":
        for (const a of expr.args) visitExpr(a, guarded);
        if (!exprUsesLoopItem(expr) && !exprUsesLoopIndex(expr) && !exprUsesOpVar(expr)) {
          const key = hoistKey(expr);
          counts.set(key, (counts.get(key) ?? 0) + 1);
          if (!guarded) unconditionalKeys.add(key);
        }
        break;
      case "op_lambda":
        visitExpr(expr.body, guarded);
        break;
      case "literal_struct":
        for (const v of Object.values(expr.fields)) visitExpr(v, guarded);
        break;
      case "literal_struct_list":
        for (const item of expr.items) {
          for (const v of Object.values(item)) visitExpr(v, guarded);
        }
        break;
      default:
        break;
    }
  }

  function visitEffectArg(arg: EffectArgExpr, guarded: boolean): void {
    if (arg.kind === "state" && arg.key_expr) {
      visitExpr(arg.key_expr, guarded);
    }
  }

  function visitLocalOps(ops: readonly LocalStateOp[], guarded: boolean): void {
    for (const op of ops) {
      if ("key_expr" in op && op.key_expr) visitExpr(op.key_expr, guarded);
      switch (op.op) {
        case "set_expr":
          visitExpr(op.expr, guarded);
          break;
        case "push_from":
          if (op.source_key_expr) visitExpr(op.source_key_expr, guarded);
          break;
        case "remove_at":
          if (op.index_expr) visitExpr(op.index_expr, guarded);
          break;
        case "set_struct_field":
        case "set_struct":
          visitExpr(op.value, guarded);
          break;
        case "push_struct":
          for (const v of Object.values(op.fields)) visitExpr(v, guarded);
          break;
        case "update_struct_at":
          visitExpr(op.index, guarded);
          for (const v of Object.values(op.fields)) visitExpr(v, guarded);
          if (op.nested_fields) {
            for (const nf of op.nested_fields) visitExpr(nf.value, guarded);
          }
          break;
        case "toggle_struct_at":
          visitExpr(op.index, guarded);
          break;
        case "clipboard_write":
          visitEffectArg(op.value, guarded);
          break;
        case "clipboard_read":
          if (op.target_key_expr) visitExpr(op.target_key_expr, guarded);
          break;
        case "plugin_effect":
          for (const a of op.args) visitEffectArg(a, guarded);
          if (op.target_key_expr) visitExpr(op.target_key_expr, guarded);
          break;
      }
    }
  }

  function visitNode(n: IrNode, guarded: boolean): void {
    const isShow = n.tag === "Show";
    for (const [k, val] of Object.entries(n.props)) {
      const propGuarded = isShow && k === "fallback" ? true : guarded;
      if (val.kind === "expr") {
        visitExpr(val.expr, propGuarded);
      } else if (val.kind === "state" && val.key_expr) {
        visitExpr(val.key_expr, propGuarded);
      } else if (val.kind === "node") {
        visitNode(val.node, propGuarded);
      } else if (val.kind === "local_action") {
        visitLocalOps(val.ops, propGuarded);
      } else if (val.kind === "local_setter" && val.key_expr) {
        visitExpr(val.key_expr, propGuarded);
      } else if (val.kind === "contract_action") {
        if (val.args) {
          for (const a of val.args) visitExpr(a, propGuarded);
        }
      } else if (val.kind === "combined_action") {
        for (const act of val.actions) {
          if (act.kind === "contract_action" && act.args) {
            for (const a of act.args) visitExpr(a, propGuarded);
          } else if (act.kind === "local_action") {
            visitLocalOps(act.ops, propGuarded);
          }
        }
      } else if (val.kind === "chart_spec") {
        if (val.data_expr) visitExpr(val.data_expr, propGuarded);
        if (val.labels_expr) visitExpr(val.labels_expr, propGuarded);
        for (const s of val.series) {
          if (s.values_expr) visitExpr(s.values_expr, propGuarded);
          if (s.x_values_expr) visitExpr(s.x_values_expr, propGuarded);
          if (s.size_values_expr) visitExpr(s.size_values_expr, propGuarded);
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
    if (n.attrs) {
      for (const [k, val] of Object.entries(n.attrs)) {
        if (k in n.props) continue;
        if (val.kind === "expr") visitExpr(val.expr, guarded);
        else if (val.kind === "state" && val.key_expr) visitExpr(val.key_expr, guarded);
      }
    }
    if (n.data_styles) {
      for (const rule of n.data_styles) {
        if (rule.cond.kind === "expr") visitExpr(rule.cond.expr, guarded);
        else if (rule.cond.kind === "state" && rule.cond.key_expr) {
          visitExpr(rule.cond.key_expr, guarded);
        }
      }
    }
    if (n.dynamic_styles) {
      for (const val of Object.values(n.dynamic_styles)) {
        if (val.kind === "expr") visitExpr(val.expr, guarded);
        else if (val.kind === "state" && val.key_expr) visitExpr(val.key_expr, guarded);
      }
    }
    if (n.dynamic_states) {
      for (const stateMap of Object.values(n.dynamic_states)) {
        if (!stateMap) continue;
        for (const val of Object.values(stateMap)) {
          if (val.kind === "expr") visitExpr(val.expr, guarded);
          else if (val.kind === "state" && val.key_expr) visitExpr(val.key_expr, guarded);
        }
      }
    }
    if (n.dynamic_dark_styles) {
      for (const val of Object.values(n.dynamic_dark_styles)) {
        if (val.kind === "expr") visitExpr(val.expr, guarded);
        else if (val.kind === "state" && val.key_expr) visitExpr(val.key_expr, guarded);
      }
    }
    const childGuarded = guarded || isShow;
    for (const child of n.children) {
      if (child.kind === "expr") visitExpr(child.expr, childGuarded);
      else if (child.kind === "state" && child.key_expr) visitExpr(child.key_expr, childGuarded);
      else if (child.kind === "node") visitNode(child.node, childGuarded);
    }
  }

  visitNode(root, false);

  const eligible = new Set<string>();
  for (const [key, count] of counts.entries()) {
    if (count >= 2 && unconditionalKeys.has(key)) eligible.add(key);
  }
  return new ViewHoistPool(eligible);
}
