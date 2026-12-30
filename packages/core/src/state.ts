import {
  DRAKI_EXPR_KIND_SYMBOL,
  makeBoolExpr,
  makeListExpr,
  makeNumExpr,
  makeStrExpr,
  toIrExpr,
  type BoolExpr,
  type BoolInput,
  type ListExpr,
  type NumExpr,
  type NumInput,
  type StrExpr,
  type StrInput,
} from "./ops.ts";
import type { ComponentScopeFrame } from "./context.ts";
import { createStateProxy, extractBinding } from "./proxy.ts";
import {
  batch,
  clipboard,
  dialog,
  focus,
  focusNext,
  focusPrevious,
  notify,
  opener,
  pluginEffect,
  screenshot,
  snapToEnd,
  windows,
  type BatchableAction,
  type EffectArgInput,
  type OpenWindowOptions,
} from "./state/effects.ts";
import {
  makeAction,
  makeSetterBinding,
  toSnakeFieldName,
  type BoolSetter,
  type NumberSetter,
  type StateSetter,
  type StringListSetter,
  type StringSetter,
} from "./state/types.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type IrChild,
  type IrShortcutDecl,
  type LocalActionBinding,
  type LocalSetterBinding,
  type LocalStateDecl,
  type LocalStateOp,
  type StateBinding,
} from "./types.ts";

export type UiStateExpr<T> = [T] extends [boolean]
  ? BoolExpr
  : [T] extends [number]
    ? NumExpr
    : [T] extends [string]
      ? StrExpr<T>
      : [T] extends [readonly string[]]
        ? ListExpr<string>
        : never;

export {
  batch,
  clipboard,
  dialog,
  focus,
  focusNext,
  focusPrevious,
  notify,
  opener,
  pluginEffect,
  screenshot,
  snapToEnd,
  windows,
  type BatchableAction,
  type BoolSetter,
  type EffectArgInput,
  type NumberSetter,
  type OpenWindowOptions,
  type StateSetter,
  type StringListSetter,
  type StringSetter,
};

export interface AllocUiStateOptions {
  scope?: ComponentScopeFrame;
  loopIndexVar?: string;
}

export class LocalStateCollector {
  public readonly decls: LocalStateDecl[] = [];
  public readonly shortcuts: IrShortcutDecl[] = [];
  public windowTitle?: IrChild[];
  private readonly usedNames = new Set<string>();
  private stateCounter = 0;
  private widgetCounter = 0;
  private componentScopeCounter = 0;

  public allocateComponentScopePrefix(componentName: string): string {
    const cleaned = componentName
      .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
      .replace(/[^A-Za-z0-9_]+/g, "_")
      .replace(/^_+|_+$/g, "")
      .toLowerCase();
    const base = cleaned && /^[a-z]/.test(cleaned) ? cleaned : "c";
    return `${base}_${this.componentScopeCounter++}`;
  }

  public allocateFieldName(preferred?: string, scope?: ComponentScopeFrame): string {
    if (preferred !== undefined) {
      const snake = toSnakeFieldName(preferred);
      if (scope) {
        if (scope.localUsedNames.has(snake)) {
          throw new StaticEvalError(
            `Duplicate useUiState field name "${preferred}" (resolved to "${snake}").`,
          );
        }
        scope.localUsedNames.add(snake);
        if (!this.usedNames.has(snake)) {
          this.usedNames.add(snake);
          return snake;
        }
        let candidate = `${scope.prefix}_${snake}`;
        let suffix = 1;
        while (this.usedNames.has(candidate)) {
          candidate = `${scope.prefix}_${snake}_${suffix++}`;
        }
        this.usedNames.add(candidate);
        return candidate;
      }
      if (this.usedNames.has(snake)) {
        throw new StaticEvalError(
          `Duplicate useUiState field name "${preferred}" (resolved to "${snake}").`,
        );
      }
      this.usedNames.add(snake);
      return snake;
    }
    while (true) {
      const candidate = `s${this.stateCounter++}`;
      if (!this.usedNames.has(candidate)) {
        this.usedNames.add(candidate);
        return candidate;
      }
    }
  }

  public allocateWidgetField(
    decl:
      | { kind: "markdown_items"; source: string }
      | { kind: "qr_data"; payload: string }
      | { kind: "text_editor"; initial: string }
      | { kind: "combo_box"; options: string[] }
      | { kind: "pane_grid"; axis: "horizontal" | "vertical"; ratio: number; paneCount: number },
  ): string {
    while (true) {
      const id = `w${this.widgetCounter++}`;
      if (!this.usedNames.has(id)) {
        this.usedNames.add(id);
        this.decls.push({ id, ...decl });
        return id;
      }
    }
  }

  public promoteNumberToFloat(field: string): void {
    const found = this.decls.find((d) => d.id === field);
    if (found && found.kind === "int") {
      (found as { kind: "float" | "int" }).kind = "float";
    }
  }

  private allocState<T extends boolean | number | string | readonly string[]>(
    initial: T,
    name?: string,
    options?: AllocUiStateOptions,
  ): [T, StateSetter<T>] {
    const id = this.allocateFieldName(name, options?.scope);
    const indexVar = options?.loopIndexVar;
    const idxTag = indexVar ? { index_var: indexVar } : {};
    const scopedDeclTag = indexVar ? { scoped_by_index: true as const } : {};
    const stateProxy = createStateProxy<T>([id], {
      source: "ui",
      ...(indexVar ? { index_var: indexVar } : {}),
    });

    const getSymbolicExprKind = (val: unknown): unknown =>
      typeof val === "object" && val !== null
        ? (val as Record<symbol, unknown>)[DRAKI_EXPR_KIND_SYMBOL]
        : undefined;

    if (typeof initial === "boolean") {
      this.decls.push({ id, kind: "bool", initial, ...scopedDeclTag });
      const baseBinding: LocalSetterBinding = {
        kind: "local_setter",
        field: id,
        valueKind: "bool",
        ...idxTag,
      };
      const fn = ((value: BoolInput) => {
        if (typeof value === "boolean") {
          return makeAction([{ op: "set_bool", field: id, value, ...idxTag }]);
        }
        const binding = extractBinding(value);
        if (binding) {
          const kind = getSymbolicExprKind(value);
          if (kind !== undefined && kind !== "bool") {
            throw new StaticEvalError(
              `Boolean state setter expects a boolean literal or symbolic boolean expression, got "${String(kind)}" expression.`,
            );
          }
          return makeAction([
            { op: "set_expr", field: id, value_kind: "bool", expr: toIrExpr(value), ...idxTag },
          ]);
        }
        throw new StaticEvalError(
          `Boolean state setter expects a boolean literal or symbolic boolean expression.`,
        );
      }) as unknown as BoolSetter & Record<symbol, unknown>;
      fn[DRAKI_BINDING_SYMBOL] = baseBinding;
      Object.defineProperty(fn, "toggle", {
        get: () => makeAction([{ op: "toggle", field: id, ...idxTag }]),
      });
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_bool", field: id, value: initial, ...idxTag }]),
      });
      return [stateProxy, fn as unknown as StateSetter<T>];
    }

    if (typeof initial === "number") {
      if (!Number.isFinite(initial)) {
        throw new StaticEvalError(`useUiState() numeric initial value must be finite.`);
      }
      const isInt = Number.isInteger(initial);
      this.decls.push({ id, kind: isInt ? "int" : "float", initial, ...scopedDeclTag });
      const baseBinding: LocalSetterBinding = {
        kind: "local_setter",
        field: id,
        valueKind: "number",
        ...idxTag,
      };
      const fn = ((value: NumInput) => {
        if (typeof value === "number") {
          if (!Number.isFinite(value)) {
            throw new StaticEvalError(`Numeric state setter expects a finite number.`);
          }
          return makeAction([{ op: "set_number", field: id, value, ...idxTag }]);
        }
        const binding = extractBinding(value);
        if (binding) {
          const kind = getSymbolicExprKind(value);
          if (kind !== undefined && kind !== "num") {
            throw new StaticEvalError(
              `Numeric state setter expects a finite number or symbolic numeric expression, got "${String(kind)}" expression.`,
            );
          }
          return makeAction([
            { op: "set_expr", field: id, value_kind: "number", expr: toIrExpr(value), ...idxTag },
          ]);
        }
        throw new StaticEvalError(
          `Numeric state setter expects a finite number or symbolic numeric expression.`,
        );
      }) as unknown as NumberSetter & Record<symbol, unknown>;
      fn[DRAKI_BINDING_SYMBOL] = baseBinding;
      fn.inc = (by = 1) => {
        if (typeof by !== "number" || !Number.isFinite(by)) {
          throw new StaticEvalError(`inc(by) expects a finite number.`);
        }
        return makeAction([{ op: "inc", field: id, by, ...idxTag }]);
      };
      fn.dec = (by = 1) => {
        if (typeof by !== "number" || !Number.isFinite(by)) {
          throw new StaticEvalError(`dec(by) expects a finite number.`);
        }
        return makeAction([{ op: "dec", field: id, by, ...idxTag }]);
      };
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_number", field: id, value: initial, ...idxTag }]),
      });
      return [stateProxy, fn as unknown as StateSetter<T>];
    }

    if (typeof initial === "string") {
      this.decls.push({ id, kind: "string", initial, ...scopedDeclTag });
      const baseBinding: LocalSetterBinding = {
        kind: "local_setter",
        field: id,
        valueKind: "string",
        ...idxTag,
      };
      const fn = ((value: StrInput) => {
        if (typeof value === "string") {
          return makeAction([{ op: "set_string", field: id, value, ...idxTag }]);
        }
        const binding = extractBinding(value);
        if (binding) {
          const kind = getSymbolicExprKind(value);
          if (kind !== undefined && kind !== "str") {
            throw new StaticEvalError(
              `String state setter expects a string literal or symbolic string expression, got "${String(kind)}" expression.`,
            );
          }
          return makeAction([
            { op: "set_expr", field: id, value_kind: "string", expr: toIrExpr(value), ...idxTag },
          ]);
        }
        throw new StaticEvalError(
          `String state setter expects a string literal or symbolic string expression.`,
        );
      }) as unknown as StringSetter & Record<symbol, unknown>;
      fn[DRAKI_BINDING_SYMBOL] = baseBinding;
      Object.defineProperty(fn, "clear", {
        get: () => makeAction([{ op: "clear_string", field: id, ...idxTag }]),
      });
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_string", field: id, value: initial, ...idxTag }]),
      });
      fn.cycle = (options: readonly string[]) => {
        if (
          !Array.isArray(options) ||
          options.length === 0 ||
          !options.every((o) => typeof o === "string")
        ) {
          throw new StaticEvalError(`cycle(options) requires a non-empty string[] literal.`);
        }
        return makeAction([{ op: "cycle_string", field: id, options: [...options], ...idxTag }]);
      };
      fn.format = (template: string) => {
        if (typeof template !== "string" || !template.includes("{}")) {
          throw new StaticEvalError(
            `format(template) requires a template string containing "{}", e.g. "Clicked: {}".`,
          );
        }
        return makeSetterBinding({
          kind: "local_setter",
          field: id,
          valueKind: "string",
          formatTemplate: template,
          ...idxTag,
        });
      };
      return [stateProxy, fn as unknown as StateSetter<T>];
    }

    if (Array.isArray(initial) && initial.every((x) => typeof x === "string")) {
      const copy = [...initial];
      this.decls.push({ id, kind: "string_list", initial: copy, ...scopedDeclTag });
      const scopeRemoveTag = indexVar ? { scope_index_var: indexVar } : {};
      const setter: StringListSetter = {
        push(value: StrInput): LocalActionBinding {
          if (typeof value === "string") {
            return makeAction([{ op: "push_literal", field: id, value, ...idxTag }]);
          }
          const binding = extractBinding(value);
          if (binding?.kind === "state" && binding.path.length === 1) {
            const stateB = binding as StateBinding;
            return makeAction([
              {
                op: "push_from",
                field: id,
                source_field: stateB.path[0]!,
                trim: true,
                skip_empty: true,
                ...idxTag,
                ...(stateB.index_var ? { source_index_var: stateB.index_var } : {}),
              },
            ]);
          }
          throw new StaticEvalError(
            `setList.push(value) expects a string literal or a useUiState("") string binding.`,
          );
        },
        removeAt(index: NumInput): LocalActionBinding {
          if (typeof index === "number" && Number.isInteger(index) && index >= 0) {
            return makeAction([
              { op: "remove_at", field: id, index_literal: index, ...scopeRemoveTag },
            ]);
          }
          const binding = extractBinding(index);
          if (binding?.kind === "loop_index") {
            return makeAction([
              { op: "remove_at", field: id, index_var: binding.varName, ...scopeRemoveTag },
            ]);
          }
          throw new StaticEvalError(
            `setList.removeAt(index) expects a non-negative integer or a loop index from items.map((item, idx) => ...) / <For>.`,
          );
        },
        get clear(): LocalActionBinding {
          return makeAction([{ op: "clear_list", field: id, ...idxTag }]);
        },
        get reset(): LocalActionBinding {
          return makeAction([
            { op: "clear_list", field: id, ...idxTag },
            ...copy.map(
              (v): LocalStateOp => ({ op: "push_literal", field: id, value: v, ...idxTag }),
            ),
          ]);
        },
      };
      return [stateProxy, setter as unknown as StateSetter<T>];
    }

    throw new StaticEvalError(
      `Unsupported useUiState() initial value. Supported types: boolean, number, string, string[].`,
    );
  }

  public addUiState(
    initial: boolean,
    name?: string,
    options?: AllocUiStateOptions,
  ): [BoolExpr, BoolSetter];
  public addUiState(
    initial: number,
    name?: string,
    options?: AllocUiStateOptions,
  ): [NumExpr, NumberSetter];
  public addUiState(
    initial: string,
    name?: string,
    options?: AllocUiStateOptions,
  ): [StrExpr, StringSetter];
  public addUiState(
    initial: readonly string[],
    name?: string,
    options?: AllocUiStateOptions,
  ): [ListExpr<string>, StringListSetter];
  public addUiState<T extends boolean | number | string | readonly string[]>(
    initial: T,
    name?: string,
    options?: AllocUiStateOptions,
  ): [UiStateExpr<T>, StateSetter<T>];
  public addUiState<T extends boolean | number | string | readonly string[]>(
    initial: T,
    name?: string,
    options?: AllocUiStateOptions,
  ): [BoolExpr | NumExpr | StrExpr | ListExpr<string>, StateSetter<T>] {
    const [rawState, setter] = this.allocState(initial, name, options);
    const binding = extractBinding(rawState)!;
    if (typeof initial === "boolean") return [makeBoolExpr(binding), setter];
    if (typeof initial === "number") return [makeNumExpr(binding), setter];
    if (typeof initial === "string") return [makeStrExpr(binding), setter];
    if (Array.isArray(initial)) return [makeListExpr<string>(binding, "str"), setter];
    throw new StaticEvalError(
      `Unsupported useUiState() initial value. Supported types: boolean, number, string, string[].`,
    );
  }

  public addTextEditor(initial = "", name?: string, scope?: ComponentScopeFrame): string {
    const id = this.allocateFieldName(name, scope);
    this.decls.push({ id, kind: "text_editor", initial });
    return createStateProxy<string>([id], { source: "ui" });
  }

  public addMarkdown(initial = "", name?: string, scope?: ComponentScopeFrame): unknown {
    const id = this.allocateFieldName(name, scope);
    this.decls.push({ id, kind: "markdown_items", source: initial });
    return createStateProxy([id], { source: "ui" });
  }
}
