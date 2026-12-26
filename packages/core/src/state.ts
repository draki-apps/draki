import {
  makeBoolExpr,
  makeListExpr,
  makeNumExpr,
  makeStrExpr,
  type BoolExpr,
  type ListExpr,
  type NumExpr,
  type NumInput,
  type StrExpr,
  type StrInput,
} from "./ops.ts";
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

export class LocalStateCollector {
  public readonly decls: LocalStateDecl[] = [];
  public readonly shortcuts: IrShortcutDecl[] = [];
  public windowTitle?: IrChild[];
  private readonly usedNames = new Set<string>();
  private stateCounter = 0;
  private widgetCounter = 0;

  public allocateFieldName(preferred?: string): string {
    if (preferred !== undefined) {
      const snake = toSnakeFieldName(preferred);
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
  ): [T, StateSetter<T>] {
    const id = this.allocateFieldName(name);
    const stateProxy = createStateProxy<T>([id], { source: "ui" });

    if (typeof initial === "boolean") {
      this.decls.push({ id, kind: "bool", initial });
      const baseBinding: LocalSetterBinding = {
        kind: "local_setter",
        field: id,
        valueKind: "bool",
      };
      const fn = ((value: boolean) => {
        if (typeof value !== "boolean") {
          throw new StaticEvalError(`Boolean state setter expects a static boolean literal.`);
        }
        return makeAction([{ op: "set_bool", field: id, value }]);
      }) as unknown as BoolSetter & Record<symbol, unknown>;
      fn[DRAKI_BINDING_SYMBOL] = baseBinding;
      Object.defineProperty(fn, "toggle", {
        get: () => makeAction([{ op: "toggle", field: id }]),
      });
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_bool", field: id, value: initial }]),
      });
      return [stateProxy, fn as unknown as StateSetter<T>];
    }

    if (typeof initial === "number") {
      if (!Number.isFinite(initial)) {
        throw new StaticEvalError(`useUiState() numeric initial value must be finite.`);
      }
      const isInt = Number.isInteger(initial);
      this.decls.push({ id, kind: isInt ? "int" : "float", initial });
      const baseBinding: LocalSetterBinding = {
        kind: "local_setter",
        field: id,
        valueKind: "number",
      };
      const fn = ((value: number) => {
        if (typeof value !== "number" || !Number.isFinite(value)) {
          throw new StaticEvalError(`Numeric state setter expects a static finite number.`);
        }
        return makeAction([{ op: "set_number", field: id, value }]);
      }) as unknown as NumberSetter & Record<symbol, unknown>;
      fn[DRAKI_BINDING_SYMBOL] = baseBinding;
      fn.inc = (by = 1) => {
        if (typeof by !== "number" || !Number.isFinite(by)) {
          throw new StaticEvalError(`inc(by) expects a finite number.`);
        }
        return makeAction([{ op: "inc", field: id, by }]);
      };
      fn.dec = (by = 1) => {
        if (typeof by !== "number" || !Number.isFinite(by)) {
          throw new StaticEvalError(`dec(by) expects a finite number.`);
        }
        return makeAction([{ op: "dec", field: id, by }]);
      };
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_number", field: id, value: initial }]),
      });
      return [stateProxy, fn as unknown as StateSetter<T>];
    }

    if (typeof initial === "string") {
      this.decls.push({ id, kind: "string", initial });
      const baseBinding: LocalSetterBinding = {
        kind: "local_setter",
        field: id,
        valueKind: "string",
      };
      const fn = ((value: string) => {
        if (typeof value !== "string") {
          throw new StaticEvalError(`String state setter expects a static string literal.`);
        }
        return makeAction([{ op: "set_string", field: id, value }]);
      }) as unknown as StringSetter & Record<symbol, unknown>;
      fn[DRAKI_BINDING_SYMBOL] = baseBinding;
      Object.defineProperty(fn, "clear", {
        get: () => makeAction([{ op: "clear_string", field: id }]),
      });
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_string", field: id, value: initial }]),
      });
      fn.cycle = (options: readonly string[]) => {
        if (
          !Array.isArray(options) ||
          options.length === 0 ||
          !options.every((o) => typeof o === "string")
        ) {
          throw new StaticEvalError(`cycle(options) requires a non-empty string[] literal.`);
        }
        return makeAction([{ op: "cycle_string", field: id, options: [...options] }]);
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
        });
      };
      return [stateProxy, fn as unknown as StateSetter<T>];
    }

    if (Array.isArray(initial) && initial.every((x) => typeof x === "string")) {
      const copy = [...initial];
      this.decls.push({ id, kind: "string_list", initial: copy });
      const setter: StringListSetter = {
        push(value: StrInput): LocalActionBinding {
          if (typeof value === "string") {
            return makeAction([{ op: "push_literal", field: id, value }]);
          }
          const binding = extractBinding(value);
          if (binding?.kind === "state" && binding.path.length === 1) {
            return makeAction([
              {
                op: "push_from",
                field: id,
                source_field: (binding as StateBinding).path[0]!,
                trim: true,
                skip_empty: true,
              },
            ]);
          }
          throw new StaticEvalError(
            `setList.push(value) expects a string literal or a useUiState("") string binding.`,
          );
        },
        removeAt(index: NumInput): LocalActionBinding {
          if (typeof index === "number" && Number.isInteger(index) && index >= 0) {
            return makeAction([{ op: "remove_at", field: id, index_literal: index }]);
          }
          const binding = extractBinding(index);
          if (binding?.kind === "loop_index") {
            return makeAction([{ op: "remove_at", field: id, index_var: binding.varName }]);
          }
          throw new StaticEvalError(
            `setList.removeAt(index) expects a non-negative integer or a loop index from items.map((item, idx) => ...) / <For>.`,
          );
        },
        get clear(): LocalActionBinding {
          return makeAction([{ op: "clear_list", field: id }]);
        },
        get reset(): LocalActionBinding {
          return makeAction([
            { op: "clear_list", field: id },
            ...copy.map((v): LocalStateOp => ({ op: "push_literal", field: id, value: v })),
          ]);
        },
      };
      return [stateProxy, setter as unknown as StateSetter<T>];
    }

    throw new StaticEvalError(
      `Unsupported useUiState() initial value. Supported types: boolean, number, string, string[].`,
    );
  }

  public addUiState(initial: boolean, name?: string): [BoolExpr, BoolSetter];
  public addUiState(initial: number, name?: string): [NumExpr, NumberSetter];
  public addUiState(initial: string, name?: string): [StrExpr, StringSetter];
  public addUiState(initial: readonly string[], name?: string): [ListExpr<string>, StringListSetter];
  public addUiState<T extends boolean | number | string | readonly string[]>(
    initial: T,
    name?: string,
  ): [UiStateExpr<T>, StateSetter<T>];
  public addUiState<T extends boolean | number | string | readonly string[]>(
    initial: T,
    name?: string,
  ): [BoolExpr | NumExpr | StrExpr | ListExpr<string>, StateSetter<T>] {
    const [rawState, setter] = this.allocState(initial, name);
    const binding = extractBinding(rawState)!;
    if (typeof initial === "boolean") return [makeBoolExpr(binding), setter];
    if (typeof initial === "number") return [makeNumExpr(binding), setter];
    if (typeof initial === "string") return [makeStrExpr(binding), setter];
    if (Array.isArray(initial)) return [makeListExpr<string>(binding, "str"), setter];
    throw new StaticEvalError(
      `Unsupported useUiState() initial value. Supported types: boolean, number, string, string[].`,
    );
  }

  public addTextEditor(initial = "", name?: string): string {
    const id = this.allocateFieldName(name);
    this.decls.push({ id, kind: "text_editor", initial });
    return createStateProxy<string>([id], { source: "ui" });
  }

  public addMarkdown(initial = "", name?: string): unknown {
    const id = this.allocateFieldName(name);
    this.decls.push({ id, kind: "markdown_items", source: initial });
    return createStateProxy([id], { source: "ui" });
  }
}
