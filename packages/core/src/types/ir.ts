import type { IrDebugMeta, IrMotionSpec, PrimitiveTag, RawHNode } from "./base.ts";
import type { IrChartSpec } from "./chart.ts";
import type { ExprBinding, IrExpr, LoopIndexBinding, StateSource } from "./expr.ts";
import type { IrLottieAssetValue } from "./lottie.ts";
import type { IrShortcutDecl } from "./shortcut.ts";

export interface StateBinding {
  kind: "state";
  path: string[];
  source?: StateSource;
  index_var?: string;
  key_expr?: IrExpr;
}

export interface LoopItemBinding {
  kind: "loop_item";
  varName: string;
  path: string[];
}

export interface ParamBinding {
  kind: "param";
  name: string;
}

export interface RoutePathnameBinding {
  kind: "route_pathname";
}

export interface RouteHashBinding {
  kind: "route_hash";
}

export interface RouteQueryBinding {
  kind: "route_query";
  key: string;
}

export interface RouteQueryHasBinding {
  kind: "route_query_has";
  key: string;
}

export interface RouteIsBinding {
  kind: "route_is";
  href: string;
}

export interface RouteStartsWithBinding {
  kind: "route_starts_with";
  prefix: string;
}

export interface RouteCanGoBackBinding {
  kind: "route_can_go_back";
}

export interface RouteCanGoForwardBinding {
  kind: "route_can_go_forward";
}

export interface RouteIsLoadingBinding {
  kind: "route_is_loading";
}

export interface RouteHasErrorBinding {
  kind: "route_has_error";
}

export interface RouteErrorMessageBinding {
  kind: "route_error_message";
}

export type RouterActionBinding =
  | { kind: "router_action"; action: "clear_error" }
  | { kind: "router_action"; action: "set_loading"; value: boolean }
  | { kind: "router_action"; action: "set_error"; message: string | null };

export interface RouteActionBinding {
  kind: "route_action";
  action: "push" | "replace" | "back" | "forward";
  href?: string;
}
export interface ThemeIsDarkBinding {
  kind: "theme_is_dark";
}

export interface ThemeIsLightBinding {
  kind: "theme_is_light";
}

export interface ThemeIsSystemBinding {
  kind: "theme_is_system";
}

export interface ThemeNameBinding {
  kind: "theme_name";
}

export interface ThemeActionBinding {
  kind: "theme_action";
  action: "toggle" | "set_light" | "set_dark" | "set_system";
}

export type RouteExprBinding =
  | RoutePathnameBinding
  | RouteHashBinding
  | RouteQueryBinding
  | RouteQueryHasBinding
  | RouteIsBinding
  | RouteStartsWithBinding
  | RouteCanGoBackBinding
  | RouteCanGoForwardBinding
  | RouteIsLoadingBinding
  | RouteHasErrorBinding
  | RouteErrorMessageBinding
  | RouterActionBinding
  | RouteActionBinding;

export type ThemeExprBinding =
  | ThemeIsDarkBinding
  | ThemeIsLightBinding
  | ThemeIsSystemBinding
  | ThemeNameBinding
  | ThemeActionBinding;

export type LocalStructFieldKind =
  | "bool"
  | "int"
  | "float"
  | "string"
  | "string_list"
  | "struct"
  | "struct_list";

export interface LocalStructField {
  name: string;
  rust_name: string;
  kind: LocalStructFieldKind;
  /** Generated Rust struct type name when `kind === "struct"` or `kind === "struct_list"`. */
  struct_name?: string;
  /** Recursive child fields when `kind === "struct"` or `kind === "struct_list"`. */
  struct_fields?: LocalStructField[];
}

export type LocalStructInitialRecord = { [key: string]: LocalStructInitialValue };

export type LocalStructInitialValue =
  | boolean
  | number
  | string
  | string[]
  | LocalStructInitialRecord
  | LocalStructInitialRecord[];

export interface NestedStructFieldUpdate {
  field_path: string[];
  struct_field: string;
  value_kind: LocalStructFieldKind;
  value: IrExpr;
}

export type LocalStateDecl =
  | { id: string; kind: "bool"; initial: boolean; scoped_by_index?: true; scoped_by_key?: true }
  | { id: string; kind: "int"; initial: number; scoped_by_index?: true; scoped_by_key?: true }
  | { id: string; kind: "float"; initial: number; scoped_by_index?: true; scoped_by_key?: true }
  | { id: string; kind: "string"; initial: string; scoped_by_index?: true; scoped_by_key?: true }
  | {
      id: string;
      kind: "string_list";
      initial: string[];
      scoped_by_index?: true;
      scoped_by_key?: true;
    }
  | {
      id: string;
      kind: "struct";
      struct_name: string;
      fields: LocalStructField[];
      initial: Record<string, LocalStructInitialValue>;
      scoped_by_index?: true;
      scoped_by_key?: true;
    }
  | {
      id: string;
      kind: "struct_list";
      struct_name: string;
      fields: LocalStructField[];
      initial: Array<Record<string, LocalStructInitialValue>>;
      scoped_by_index?: true;
      scoped_by_key?: true;
    }
  | { id: string; kind: "markdown_items"; source: string }
  | { id: string; kind: "qr_data"; payload: string }
  | { id: string; kind: "text_editor"; initial: string }
  | { id: string; kind: "combo_box"; options: string[] }
  | {
      id: string;
      kind: "pane_grid";
      axis: "horizontal" | "vertical";
      ratio: number;
      paneCount: number;
    };

export type EffectArgExpr =
  | { kind: "string"; value: string }
  | { kind: "number"; value: number }
  | { kind: "boolean"; value: boolean }
  | { kind: "state"; field: string; source?: StateSource; index_var?: string; key_expr?: IrExpr }
  | { kind: "param"; name: string }
  | { kind: "route_pathname" };

export type LocalStateOp =
  | { op: "set_bool"; field: string; value: boolean; index_var?: string; key_expr?: IrExpr }
  | { op: "toggle"; field: string; index_var?: string; key_expr?: IrExpr }
  | { op: "set_number"; field: string; value: number; index_var?: string; key_expr?: IrExpr }
  | { op: "inc"; field: string; by: number; index_var?: string; key_expr?: IrExpr }
  | { op: "dec"; field: string; by: number; index_var?: string; key_expr?: IrExpr }
  | { op: "set_string"; field: string; value: string; index_var?: string; key_expr?: IrExpr }
  | {
      op: "cycle_string";
      field: string;
      options: string[];
      index_var?: string;
      key_expr?: IrExpr;
    }
  | { op: "push_literal"; field: string; value: string; index_var?: string; key_expr?: IrExpr }
  | {
      op: "push_from";
      field: string;
      source_field: string;
      /** Set when the source field lives on the contract model (`source: "data"`). */
      source?: StateSource;
      trim: boolean;
      skip_empty: boolean;
      index_var?: string;
      key_expr?: IrExpr;
      source_index_var?: string;
      source_key_expr?: IrExpr;
    }
  | { op: "clear_list"; field: string; index_var?: string; key_expr?: IrExpr }
  | {
      op: "remove_at";
      field: string;
      index_var?: string;
      index_literal?: number;
      index_expr?: IrExpr;
      scope_index_var?: string;
      key_expr?: IrExpr;
    }
  | { op: "clear_string"; field: string; index_var?: string; key_expr?: IrExpr }
  | {
      op: "set_expr";
      field: string;
      value_kind: "bool" | "number" | "string";
      expr: IrExpr;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | {
      op: "set_struct_field";
      field: string;
      struct_field: string;
      /** Present when targeting a nested struct field (e.g. `["profile", "bio"]`). */
      field_path?: string[];
      value_kind: LocalStructFieldKind;
      value: IrExpr;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | {
      op: "set_struct";
      field: string;
      value: IrExpr;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | {
      op: "toggle_struct_field";
      field: string;
      struct_field: string;
      /** Present when targeting a nested boolean struct field (e.g. `["profile", "verified"]`). */
      field_path?: string[];
      index_var?: string;
      key_expr?: IrExpr;
    }
  | {
      op: "reset_struct";
      field: string;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | {
      op: "push_struct";
      field: string;
      fields: Record<string, IrExpr>;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | {
      op: "update_struct_at";
      field: string;
      index: IrExpr;
      fields: Record<string, IrExpr>;
      /** Optional nested dot-path field updates inside the target struct element. */
      nested_fields?: NestedStructFieldUpdate[];
      index_var?: string;
      key_expr?: IrExpr;
    }
  | {
      op: "toggle_struct_at";
      field: string;
      index: IrExpr;
      struct_field: string;
      /** Present when targeting a nested boolean struct field (e.g. `["profile", "verified"]`). */
      field_path?: string[];
      index_var?: string;
      key_expr?: IrExpr;
    }
  | {
      op: "reset_struct_list";
      field: string;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | { op: "clipboard_write"; value: EffectArgExpr }
  | {
      op: "clipboard_read";
      target_field: string;
      target_index_var?: string;
      target_key_expr?: IrExpr;
    }
  | { op: "widget_focus"; target_id: string }
  | { op: "widget_focus_next" }
  | { op: "widget_focus_previous" }
  | { op: "widget_blur" }
  | { op: "widget_snap_to_end"; target_id: string }
  | {
      op: "plugin_effect";
      plugin: string;
      command: string;
      args: EffectArgExpr[];
      target_field?: string;
      target_index_var?: string;
      target_key_expr?: IrExpr;
    };

export interface LocalActionBinding {
  kind: "local_action";
  ops: LocalStateOp[];
}

export interface LocalSetterBinding {
  kind: "local_setter";
  field: string;
  valueKind: "bool" | "number" | "string" | "string_list";
  formatTemplate?: string;
  index_var?: string;
  key_expr?: IrExpr;
}

export interface LocalWidgetActionBinding {
  kind: "local_widget_action";
  field: string;
  widgetKind: "text_editor" | "pane_grid_resize" | "pane_grid_drag";
  syncMarkdownField?: string;
  dirtyField?: string;
}

export interface ContractActionBinding {
  kind: "contract_action";
  /** PascalCase variant name on the generated Rust Message enum (e.g. "OpenFilteredFile"). */
  variant: string;
  /** Bound arguments passed at the TSX call site (literals, loop_index, state, etc.). */
  args?: IrExpr[];
  /** True when the handler is passed directly as a payload receiver (`onChange={actions.setQuery}`). */
  acceptsPayload?: boolean;
  /** When single arg is a `#[draki_enum]`, records the Rust enum type name (e.g. "ViewMode"). */
  enumType?: string;
}

export type CombinedActionItem =
  | ContractActionBinding
  | LocalActionBinding
  | RouteActionBinding
  | RouterActionBinding
  | ThemeActionBinding;

export interface CombinedActionBinding {
  kind: "combined_action";
  actions: CombinedActionItem[];
}

export interface IrDataStyleRule {
  /** Data attribute suffix (e.g. "active" for `data-active`). */
  attr: string;
  /** Optional equality value for `data-[attr=value]:...`; omitted for boolean presence `data-[attr]:...`. */
  value?: string;
  /** Lowered dynamic binding from the element's `data-<attr>` prop. */
  cond: IrValue;
  props?: Record<string, IrValue>;
  states?: Partial<Record<InteractionState, Record<string, IrValue>>>;
  dark_props?: Record<string, IrValue>;
  dark_states?: Partial<Record<InteractionState, Record<string, IrValue>>>;
}

export interface IrTableColumn {
  header_text?: string;
  header_node?: IrNode;
  cell?: IrNode;
  static_cells?: IrNode[];
  width?: Extract<IrValue, { kind: "length" }>;
  align_x?: import("./base.ts").Alignment;
  align_y?: import("./base.ts").Alignment;
}

export interface IrTableSpec {
  kind: "table_spec";
  rows_state?: string[];
  rows_state_source?: StateSource;
  static_row_count?: number;
  columns: IrTableColumn[];
}

export interface IrPaneGridSpec {
  kind: "pane_grid_spec";
  panes: Array<{ title?: string; body: IrNode }>;
}

export type DrakiBinding =
  | StateBinding
  | LoopItemBinding
  | LoopIndexBinding
  | ExprBinding
  | ParamBinding
  | RouteExprBinding
  | ThemeExprBinding
  | LocalActionBinding
  | LocalSetterBinding
  | LocalWidgetActionBinding
  | ContractActionBinding
  | CombinedActionBinding;

export type IrValue =
  | { kind: "string"; value: string }
  | { kind: "string_list"; values: string[] }
  | { kind: "number"; value: number }
  | { kind: "boolean"; value: boolean }
  | { kind: "color"; r: number; g: number; b: number; a?: number }
  | { kind: "gradient"; angle_deg: number; stops: import("./base.ts").IrGradientStop[] }
  | { kind: "image_asset"; file_name: string }
  | { kind: "length"; mode: "fill" }
  | { kind: "length"; mode: "shrink" }
  | { kind: "length"; mode: "fixed"; value: number }
  | { kind: "length"; mode: "portion"; value: number }
  | {
      kind: "padding";
      top: number;
      right: number;
      bottom: number;
      left: number;
    }
  | {
      kind: "radius";
      top_left: number;
      top_right: number;
      bottom_right: number;
      bottom_left: number;
    }
  | {
      kind: "shadow";
      r: number;
      g: number;
      b: number;
      a: number;
      offset_x: number;
      offset_y: number;
      blur_radius: number;
    }
  | {
      kind: "state";
      path: string[];
      source?: StateSource;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | { kind: "loop_item"; var_name: string; path: string[] }
  | { kind: "loop_index"; var_name: string }
  | { kind: "expr"; expr: IrExpr }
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
  | RouterActionBinding
  | RouteActionBinding
  | { kind: "theme_is_dark" }
  | { kind: "theme_is_light" }
  | { kind: "theme_is_system" }
  | { kind: "theme_name" }
  | { kind: "theme_action"; action: "toggle" | "set_light" | "set_dark" | "set_system" }
  | LocalActionBinding
  | LocalSetterBinding
  | LocalWidgetActionBinding
  | ContractActionBinding
  | CombinedActionBinding
  | IrMotionSpec
  | IrTableSpec
  | IrPaneGridSpec
  | IrChartSpec
  | IrLottieAssetValue
  | { kind: "plugin_data"; plugin: string; type: string; data: unknown }
  | { kind: "node"; node: IrNode };

export type IrChild =
  | { kind: "node"; node: IrNode }
  | { kind: "text"; value: string }
  | {
      kind: "state";
      path: string[];
      source?: StateSource;
      index_var?: string;
      key_expr?: IrExpr;
    }
  | { kind: "loop_item"; var_name: string; path: string[] }
  | { kind: "loop_index"; var_name: string }
  | { kind: "expr"; expr: IrExpr }
  | { kind: "param"; name: string }
  | { kind: "route_pathname" }
  | { kind: "route_hash" }
  | { kind: "route_query"; key: string }
  | { kind: "route_error_message" }
  | { kind: "theme_name" };

export type InteractionState = "hovered" | "pressed" | "disabled";

export interface DarkStyleOverrides {
  props?: Record<string, IrValue>;
  states?: Partial<Record<InteractionState, Record<string, IrValue>>>;
}

export interface IrNode {
  tag: PrimitiveTag;
  props: Record<string, IrValue>;
  attrs?: Record<string, IrValue>;
  states?: Partial<Record<InteractionState, Record<string, IrValue>>>;
  dark?: DarkStyleOverrides;
  data_styles?: IrDataStyleRule[];
  dynamic_styles?: Record<string, IrValue>;
  dynamic_states?: Partial<Record<InteractionState, Record<string, IrValue>>>;
  dynamic_dark_styles?: Record<string, IrValue>;
  children: IrChild[];
  debug?: IrDebugMeta;
}

export interface IrDocument {
  version: 1;
  kind: "page" | "layout";
  source: string;
  local_states?: LocalStateDecl[];
  window_title?: IrChild[];
  shortcuts?: IrShortcutDecl[];
  root: IrNode;
}

export type SymbolicParams<
  TParams extends Record<string, string> = Record<string, never>,
> = {
  readonly [K in keyof TParams]: string;
};

export interface SymbolicSearchParams {
  get(key: string): string;
  has(key: string): boolean;
}

export interface SymbolicRoute {
  readonly pathname: string;
  readonly hash: string;
  readonly canGoBack: boolean;
  readonly canGoForward: boolean;
  readonly isLoading: boolean;
  readonly hasError: boolean;
  readonly errorMessage: string;
  readonly clearError: RouterActionBinding;
  setLoading(loading: boolean): RouterActionBinding;
  setError(message: string | null): RouterActionBinding;
  readonly goBack: RouteActionBinding;
  readonly goForward: RouteActionBinding;
  is(href: string): boolean;
  startsWith(prefix: string): boolean;
  push(href: string): RouteActionBinding;
  replace(href: string): RouteActionBinding;
}

export interface SymbolicTheme {
  readonly isDark: boolean;
  readonly isLight: boolean;
  readonly isSystem: boolean;
  readonly current: string;
  readonly toggle: ThemeActionBinding;
  readonly setLight: ThemeActionBinding;
  readonly setDark: ThemeActionBinding;
  readonly setSystem: ThemeActionBinding;
  set(mode: "light" | "dark" | "system"): ThemeActionBinding;
}

export type LayoutProps<
  TSlots extends Record<string, RawHNode> = Record<never, RawHNode>,
> = {
  children: RawHNode;
} & TSlots;
