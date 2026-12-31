export type StateSource = "data" | "ui";

export type IrExpr =
  | {
      kind: "state";
      path: string[];
      source?: StateSource;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | { kind: "loop_item"; var_name: string; path: string[] }
  | { kind: "loop_index"; var_name: string }
  | { kind: "param"; name: string }
  | { kind: "route_pathname" }
  | { kind: "route_hash" }
  | { kind: "route_query"; key: string }
  | { kind: "route_query_has"; key: string }
  | { kind: "route_is"; href: string }
  | { kind: "route_starts_with"; prefix: string }
  | { kind: "route_can_go_back" }
  | { kind: "route_can_go_forward" }
  | { kind: "route_is_loading" }
  | { kind: "route_has_error" }
  | { kind: "route_error_message" }
  | { kind: "theme_is_dark" }
  | { kind: "theme_is_light" }
  | { kind: "theme_is_system" }
  | { kind: "theme_name" }
  | { kind: "literal_bool"; value: boolean }
  | { kind: "literal_number"; value: number }
  | { kind: "literal_string"; value: string }
  | { kind: "literal_string_list"; values: string[] }
  | { kind: "literal_struct"; struct_name?: string; fields: Record<string, IrExpr> }
  | { kind: "literal_struct_list"; struct_name?: string; items: Array<Record<string, IrExpr>> }
  | { kind: "method_call"; method: string; args: IrExpr[]; is_list?: boolean }
  | { kind: "op_call"; op: string; args: IrExpr[]; is_list?: boolean }
  | { kind: "op_lambda"; params: string[]; body: IrExpr }
  | { kind: "op_var"; name: string; path?: string[] };

export interface ExprBinding {
  kind: "expr";
  expr: IrExpr;
}

export interface LoopIndexBinding {
  kind: "loop_index";
  varName: string;
}
