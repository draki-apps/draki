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

  function visitExpr(expr: IrExpr): void {
    switch (expr.kind) {
      case "state":
        if (expr.key_expr) visitExpr(expr.key_expr);
        break;
      case "method_call":
      case "op_call":
        for (const a of expr.args) visitExpr(a);
        if (!exprUsesLoopItem(expr) && !exprUsesLoopIndex(expr) && !exprUsesOpVar(expr)) {
          const key = hoistKey(expr);
          counts.set(key, (counts.get(key) ?? 0) + 1);
        }
        break;
      case "op_lambda":
        visitExpr(expr.body);
        break;
      case "literal_struct":
        for (const v of Object.values(expr.fields)) visitExpr(v);
        break;
      case "literal_struct_list":
        for (const item of expr.items) {
          for (const v of Object.values(item)) visitExpr(v);
        }
        break;
      default:
        break;
    }
  }

  function visitEffectArg(arg: EffectArgExpr): void {
    if (arg.kind === "state" && arg.key_expr) {
      visitExpr(arg.key_expr);
    }
  }

  function visitLocalOps(ops: readonly LocalStateOp[]): void {
    for (const op of ops) {
      if ("key_expr" in op && op.key_expr) visitExpr(op.key_expr);
      switch (op.op) {
        case "set_expr":
          visitExpr(op.expr);
          break;
        case "push_from":
          if (op.source_key_expr) visitExpr(op.source_key_expr);
          break;
        case "remove_at":
          if (op.index_expr) visitExpr(op.index_expr);
          break;
        case "set_struct_field":
        case "set_struct":
          visitExpr(op.value);
          break;
        case "push_struct":
          for (const v of Object.values(op.fields)) visitExpr(v);
          break;
        case "update_struct_at":
          visitExpr(op.index);
          for (const v of Object.values(op.fields)) visitExpr(v);
          if (op.nested_fields) {
            for (const nf of op.nested_fields) visitExpr(nf.value);
          }
          break;
        case "toggle_struct_at":
          visitExpr(op.index);
          break;
        case "clipboard_write":
          visitEffectArg(op.value);
          break;
        case "plugin_effect":
          for (const a of op.args) visitEffectArg(a);
          break;
      }
    }
  }

  function visitNode(n: IrNode): void {
    for (const val of Object.values(n.props)) {
      if (val.kind === "expr") {
        visitExpr(val.expr);
      } else if (val.kind === "state" && val.key_expr) {
        visitExpr(val.key_expr);
      } else if (val.kind === "node") {
        visitNode(val.node);
      } else if (val.kind === "local_action") {
        visitLocalOps(val.ops);
      } else if (val.kind === "local_setter" && val.key_expr) {
        visitExpr(val.key_expr);
      } else if (val.kind === "contract_action") {
        if (val.args) {
          for (const a of val.args) visitExpr(a);
        }
      } else if (val.kind === "combined_action") {
        for (const act of val.actions) {
          if (act.kind === "contract_action" && act.args) {
            for (const a of act.args) visitExpr(a);
          } else if (act.kind === "local_action") {
            visitLocalOps(act.ops);
          }
        }
      } else if (val.kind === "chart_spec") {
        if (val.data_expr) visitExpr(val.data_expr);
        if (val.labels_expr) visitExpr(val.labels_expr);
        for (const s of val.series) {
          if (s.values_expr) visitExpr(s.values_expr);
          if (s.x_values_expr) visitExpr(s.x_values_expr);
          if (s.size_values_expr) visitExpr(s.size_values_expr);
        }
      } else if (val.kind === "table_spec") {
        for (const col of val.columns) {
          if (col.header_node) visitNode(col.header_node);
          if (col.cell) visitNode(col.cell);
          if (col.static_cells) {
            for (const c of col.static_cells) visitNode(c);
          }
        }
      } else if (val.kind === "pane_grid_spec") {
        for (const pane of val.panes) visitNode(pane.body);
      }
    }
    if (n.attrs) {
      for (const [k, val] of Object.entries(n.attrs)) {
        if (k in n.props) continue;
        if (val.kind === "expr") visitExpr(val.expr);
        else if (val.kind === "state" && val.key_expr) visitExpr(val.key_expr);
      }
    }
    if (n.data_styles) {
      for (const rule of n.data_styles) {
        if (rule.cond.kind === "expr") visitExpr(rule.cond.expr);
        else if (rule.cond.kind === "state" && rule.cond.key_expr) visitExpr(rule.cond.key_expr);
      }
    }
    if (n.dynamic_styles) {
      for (const val of Object.values(n.dynamic_styles)) {
        if (val.kind === "expr") visitExpr(val.expr);
        else if (val.kind === "state" && val.key_expr) visitExpr(val.key_expr);
      }
    }
    if (n.dynamic_states) {
      for (const stateMap of Object.values(n.dynamic_states)) {
        if (!stateMap) continue;
        for (const val of Object.values(stateMap)) {
          if (val.kind === "expr") visitExpr(val.expr);
          else if (val.kind === "state" && val.key_expr) visitExpr(val.key_expr);
        }
      }
    }
    if (n.dynamic_dark_styles) {
      for (const val of Object.values(n.dynamic_dark_styles)) {
        if (val.kind === "expr") visitExpr(val.expr);
        else if (val.kind === "state" && val.key_expr) visitExpr(val.key_expr);
      }
    }
    for (const child of n.children) {
      if (child.kind === "expr") visitExpr(child.expr);
      else if (child.kind === "state" && child.key_expr) visitExpr(child.key_expr);
      else if (child.kind === "node") visitNode(child.node);
    }
  }

  visitNode(root);

  const eligible = new Set<string>();
  for (const [key, count] of counts.entries()) {
    if (count >= 2) eligible.add(key);
  }
  return new ViewHoistPool(eligible);
}
