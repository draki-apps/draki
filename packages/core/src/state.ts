import {
  DRAKI_EXPR_KIND_SYMBOL,
  makeBoolExpr,
  makeListExpr,
  makeNumExpr,
  makeStrExpr,
  makeStructExpr,
  toIrExpr,
  type BoolExpr,
  type BoolInput,
  type ListExpr,
  type NumExpr,
  type NumInput,
  type StrExpr,
  type StrInput,
  type StructFieldKind,
  type StructSchema,
} from "./ops.ts";
import type { ComponentScopeFrame } from "./context.ts";
import { createStateProxy, extractBinding } from "./proxy.ts";
import { toPascalCase } from "./router/url.ts";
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
  type BoolFieldKeys,
  type BoolSetter,
  type LocalStructConstraint,
  type LocalStructFieldValue,
  type LocalStructRecord,
  type NumberSetter,
  type StateSetter,
  type StringListSetter,
  type StringSetter,
  type StructFieldExpr,
  type StructFieldInput,
  type StructListSetter,
  type StructSetter,
  type StructStateProxy,
  type UiStateInitial,
} from "./state/types.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type IrChild,
  type IrExpr,
  type IrShortcutDecl,
  type LocalActionBinding,
  type LocalSetterBinding,
  type LocalStateDecl,
  type LocalStateOp,
  type LocalStructField,
  type LocalStructFieldKind,
  type LocalStructInitialValue,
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
        : [T] extends [readonly (infer Item extends object)[]]
          ? ListExpr<StructStateProxy<Item>>
          : [T] extends [object]
            ? StructStateProxy<T>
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
  type BoolFieldKeys,
  type BoolSetter,
  type EffectArgInput,
  type LocalStructConstraint,
  type LocalStructFieldValue,
  type LocalStructRecord,
  type NumberSetter,
  type OpenWindowOptions,
  type StateSetter,
  type StringListSetter,
  type StringSetter,
  type StructFieldExpr,
  type StructFieldInput,
  type StructListSetter,
  type StructSetter,
  type StructStateProxy,
  type UiStateInitial,
};

export interface AllocUiStateOptions {
  scope?: ComponentScopeFrame;
  loopIndexVar?: string;
  loopKeyExpr?: IrExpr;
}

function getSymbolicExprKind(val: unknown): unknown {
  return typeof val === "object" && val !== null
    ? (val as Record<symbol, unknown>)[DRAKI_EXPR_KIND_SYMBOL]
    : undefined;
}

function isPlainStructObject(value: unknown): value is Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  if (extractBinding(value) !== null) return false;
  const proto = Object.getPrototypeOf(value);
  return proto === Object.prototype || proto === null;
}

function classifyStructFieldValue(
  value: unknown,
  fieldPath: string,
): { kind: LocalStructFieldKind; cloned: LocalStructInitialValue } {
  if (typeof value === "boolean") {
    return { kind: "bool", cloned: value };
  }
  if (typeof value === "number") {
    if (!Number.isFinite(value)) {
      throw new StaticEvalError(
        `useUiState() struct field "${fieldPath}" numeric initial value must be finite.`,
      );
    }
    return { kind: Number.isInteger(value) ? "int" : "float", cloned: value };
  }
  if (typeof value === "string") {
    return { kind: "string", cloned: value };
  }
  if (Array.isArray(value) && value.every((item) => typeof item === "string")) {
    return { kind: "string_list", cloned: [...value] };
  }
  throw new StaticEvalError(
    `Unsupported useUiState() struct field "${fieldPath}". Supported field types: boolean, finite number, string, string[].`,
  );
}

function parseStructInitial(
  obj: unknown,
  label: string,
): { fields: LocalStructField[]; initial: Record<string, LocalStructInitialValue> } {
  if (!isPlainStructObject(obj)) {
    throw new StaticEvalError(
      `${label} expects a non-empty plain struct object with boolean, number, string, or string[] fields.`,
    );
  }
  const entries = Object.entries(obj);
  if (entries.length === 0) {
    throw new StaticEvalError(
      `${label} cannot be an empty object; define at least one typed field.`,
    );
  }
  const fields: LocalStructField[] = [];
  const initial: Record<string, LocalStructInitialValue> = {};
  const seenRustNames = new Set<string>();
  for (const [rawName, rawVal] of entries) {
    const rustName = toSnakeFieldName(rawName);
    if (seenRustNames.has(rustName)) {
      throw new StaticEvalError(
        `Duplicate normalized struct field "${rustName}" in ${label} (from "${rawName}").`,
      );
    }
    seenRustNames.add(rustName);
    const { kind, cloned } = classifyStructFieldValue(rawVal, rawName);
    fields.push({ name: rawName, rust_name: rustName, kind });
    initial[rustName] = cloned;
  }
  return { fields, initial };
}

function parseStructListInitial(
  items: readonly unknown[],
  label: string,
): { fields: LocalStructField[]; initial: Array<Record<string, LocalStructInitialValue>> } {
  if (items.length === 0) {
    throw new StaticEvalError(
      `${label} struct list initial value must be a non-empty array of plain struct objects.`,
    );
  }
  const first = parseStructInitial(items[0], `${label}[0]`);
  const fields = first.fields.map((f) => ({ ...f }));
  const initial: Array<Record<string, LocalStructInitialValue>> = [first.initial];

  for (let i = 1; i < items.length; i++) {
    const elem = items[i];
    if (!isPlainStructObject(elem)) {
      throw new StaticEvalError(
        `${label}[${i}] must be a plain struct object matching ${label}[0].`,
      );
    }
    const elemKeys = Object.keys(elem);
    if (elemKeys.length !== fields.length) {
      throw new StaticEvalError(
        `${label}[${i}] has mismatched keys (${elemKeys.join(", ")}); expected keys matching ${label}[0] (${fields.map((f) => f.name).join(", ")}).`,
      );
    }
    const row: Record<string, LocalStructInitialValue> = {};
    for (const field of fields) {
      if (!Object.prototype.hasOwnProperty.call(elem, field.name)) {
        throw new StaticEvalError(
          `${label}[${i}] is missing required field "${field.name}" declared in ${label}[0].`,
        );
      }
      const { kind, cloned } = classifyStructFieldValue(
        elem[field.name],
        `${label}[${i}].${field.name}`,
      );
      if (kind !== field.kind) {
        if (
          (field.kind === "int" && kind === "float") ||
          (field.kind === "float" && kind === "int")
        ) {
          field.kind = "float";
        } else {
          throw new StaticEvalError(
            `${label}[${i}].${field.name} has incompatible type "${kind}"; expected "${field.kind}".`,
          );
        }
      }
      row[field.rust_name] = cloned;
    }
    initial.push(row);
  }

  return { fields, initial };
}

function buildStructSchemaAndNames(fields: readonly LocalStructField[]): {
  schema: StructSchema;
  fieldNames: Record<string, string>;
} {
  const schema: Record<string, StructFieldKind> = {};
  const fieldNames: Record<string, string> = {};
  for (const f of fields) {
    schema[f.name] =
      f.kind === "bool"
        ? "bool"
        : f.kind === "int" || f.kind === "float"
          ? "num"
          : f.kind === "string"
            ? "str"
            : "list_str";
    fieldNames[f.name] = f.rust_name;
  }
  return { schema, fieldNames };
}

function lowerStructFieldValue(
  field: LocalStructField,
  value: unknown,
  label: string,
): IrExpr {
  if (field.kind === "bool") {
    if (typeof value === "boolean") return { kind: "literal_bool", value };
    const binding = extractBinding(value);
    if (binding) {
      const kind = getSymbolicExprKind(value);
      if (kind !== undefined && kind !== "bool") {
        throw new StaticEvalError(
          `${label} expects a boolean literal or symbolic boolean expression for "${field.name}", got "${String(kind)}" expression.`,
        );
      }
      return toIrExpr(value);
    }
    throw new StaticEvalError(
      `${label} expects a boolean literal or symbolic boolean expression for "${field.name}".`,
    );
  }
  if (field.kind === "int" || field.kind === "float") {
    if (typeof value === "number") {
      if (!Number.isFinite(value)) {
        throw new StaticEvalError(
          `${label} expects a finite number for "${field.name}".`,
        );
      }
      return { kind: "literal_number", value };
    }
    const binding = extractBinding(value);
    if (binding) {
      const kind = getSymbolicExprKind(value);
      if (kind !== undefined && kind !== "num") {
        throw new StaticEvalError(
          `${label} expects a finite number or symbolic numeric expression for "${field.name}", got "${String(kind)}" expression.`,
        );
      }
      return toIrExpr(value);
    }
    throw new StaticEvalError(
      `${label} expects a finite number or symbolic numeric expression for "${field.name}".`,
    );
  }
  if (field.kind === "string") {
    if (typeof value === "string") return { kind: "literal_string", value };
    const binding = extractBinding(value);
    if (binding) {
      const kind = getSymbolicExprKind(value);
      if (kind !== undefined && kind !== "str") {
        throw new StaticEvalError(
          `${label} expects a string literal or symbolic string expression for "${field.name}", got "${String(kind)}" expression.`,
        );
      }
      return toIrExpr(value);
    }
    throw new StaticEvalError(
      `${label} expects a string literal or symbolic string expression for "${field.name}".`,
    );
  }
  // string_list
  if (Array.isArray(value) && value.every((v) => typeof v === "string")) {
    return { kind: "literal_string_list", values: [...value] };
  }
  const binding = extractBinding(value);
  if (binding) {
    const kind = getSymbolicExprKind(value);
    if (kind !== undefined && kind !== "list") {
      throw new StaticEvalError(
        `${label} expects a string[] literal or symbolic list expression for "${field.name}", got "${String(kind)}" expression.`,
      );
    }
    return toIrExpr(value);
  }
  throw new StaticEvalError(
    `${label} expects a string[] literal or symbolic string list expression for "${field.name}".`,
  );
}

function lowerStructListIndex(index: unknown, label: string): IrExpr {
  if (typeof index === "number") {
    if (!Number.isInteger(index) || index < 0) {
      throw new StaticEvalError(
        `${label} expects a non-negative integer or symbolic numeric expression.`,
      );
    }
    return { kind: "literal_number", value: index };
  }
  const binding = extractBinding(index);
  if (binding) {
    const kind = getSymbolicExprKind(index);
    if (kind !== undefined && kind !== "num") {
      throw new StaticEvalError(
        `${label} expects a non-negative integer or symbolic numeric expression, got "${String(kind)}" expression.`,
      );
    }
    return toIrExpr(index);
  }
  throw new StaticEvalError(
    `${label} expects a non-negative integer or symbolic numeric expression.`,
  );
}

function makeRemoveAtOp(
  id: string,
  index: NumInput,
  scopeRemoveTag: { scope_index_var?: string; key_expr?: IrExpr },
): LocalActionBinding {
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
  if (binding) {
    const kind = getSymbolicExprKind(index);
    if (kind !== undefined && kind !== "num") {
      throw new StaticEvalError(
        `removeAt(index) expects a non-negative integer or symbolic numeric expression, got "${String(kind)}" expression.`,
      );
    }
    return makeAction([
      { op: "remove_at", field: id, index_expr: toIrExpr(index), ...scopeRemoveTag },
    ]);
  }
  throw new StaticEvalError(
    `setList.removeAt(index) expects a non-negative integer or a loop index / numeric expression from items.map((item, idx) => ...) / <For>.`,
  );
}

export class LocalStateCollector {
  public readonly decls: LocalStateDecl[] = [];
  public readonly shortcuts: IrShortcutDecl[] = [];
  public windowTitle?: IrChild[];
  private readonly usedNames = new Set<string>();
  private readonly usedStructNames = new Set<string>();
  private stateCounter = 0;
  private widgetCounter = 0;
  private componentScopeCounter = 0;

  private allocateStructName(id: string, suffix: "" | "Item"): string {
    const base = `Ui${toPascalCase(id)}${suffix}`;
    if (!this.usedStructNames.has(base)) {
      this.usedStructNames.add(base);
      return base;
    }
    let n = 2;
    while (this.usedStructNames.has(`${base}${n}`)) {
      n++;
    }
    const candidate = `${base}${n}`;
    this.usedStructNames.add(candidate);
    return candidate;
  }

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
    const keyExpr = options?.loopKeyExpr;
    const scopeTag = keyExpr
      ? { key_expr: keyExpr }
      : indexVar
        ? { index_var: indexVar }
        : {};
    const scopedDeclTag = keyExpr
      ? { scoped_by_key: true as const }
      : indexVar
        ? { scoped_by_index: true as const }
        : {};
    const stateProxy = createStateProxy<T>([id], {
      source: "ui",
      ...scopeTag,
    });

    if (typeof initial === "boolean") {
      this.decls.push({ id, kind: "bool", initial, ...scopedDeclTag });
      const baseBinding: LocalSetterBinding = {
        kind: "local_setter",
        field: id,
        valueKind: "bool",
        ...scopeTag,
      };
      const fn = ((value: BoolInput) => {
        if (typeof value === "boolean") {
          return makeAction([{ op: "set_bool", field: id, value, ...scopeTag }]);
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
            { op: "set_expr", field: id, value_kind: "bool", expr: toIrExpr(value), ...scopeTag },
          ]);
        }
        throw new StaticEvalError(
          `Boolean state setter expects a boolean literal or symbolic boolean expression.`,
        );
      }) as unknown as BoolSetter & Record<symbol, unknown>;
      fn[DRAKI_BINDING_SYMBOL] = baseBinding;
      Object.defineProperty(fn, "toggle", {
        get: () => makeAction([{ op: "toggle", field: id, ...scopeTag }]),
      });
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_bool", field: id, value: initial, ...scopeTag }]),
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
        ...scopeTag,
      };
      const fn = ((value: NumInput) => {
        if (typeof value === "number") {
          if (!Number.isFinite(value)) {
            throw new StaticEvalError(`Numeric state setter expects a finite number.`);
          }
          return makeAction([{ op: "set_number", field: id, value, ...scopeTag }]);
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
            { op: "set_expr", field: id, value_kind: "number", expr: toIrExpr(value), ...scopeTag },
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
        return makeAction([{ op: "inc", field: id, by, ...scopeTag }]);
      };
      fn.dec = (by = 1) => {
        if (typeof by !== "number" || !Number.isFinite(by)) {
          throw new StaticEvalError(`dec(by) expects a finite number.`);
        }
        return makeAction([{ op: "dec", field: id, by, ...scopeTag }]);
      };
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_number", field: id, value: initial, ...scopeTag }]),
      });
      return [stateProxy, fn as unknown as StateSetter<T>];
    }

    if (typeof initial === "string") {
      this.decls.push({ id, kind: "string", initial, ...scopedDeclTag });
      const baseBinding: LocalSetterBinding = {
        kind: "local_setter",
        field: id,
        valueKind: "string",
        ...scopeTag,
      };
      const fn = ((value: StrInput) => {
        if (typeof value === "string") {
          return makeAction([{ op: "set_string", field: id, value, ...scopeTag }]);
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
            { op: "set_expr", field: id, value_kind: "string", expr: toIrExpr(value), ...scopeTag },
          ]);
        }
        throw new StaticEvalError(
          `String state setter expects a string literal or symbolic string expression.`,
        );
      }) as unknown as StringSetter & Record<symbol, unknown>;
      fn[DRAKI_BINDING_SYMBOL] = baseBinding;
      Object.defineProperty(fn, "clear", {
        get: () => makeAction([{ op: "clear_string", field: id, ...scopeTag }]),
      });
      Object.defineProperty(fn, "reset", {
        get: () => makeAction([{ op: "set_string", field: id, value: initial, ...scopeTag }]),
      });
      fn.cycle = (options: readonly string[]) => {
        if (
          !Array.isArray(options) ||
          options.length === 0 ||
          !options.every((o) => typeof o === "string")
        ) {
          throw new StaticEvalError(`cycle(options) requires a non-empty string[] literal.`);
        }
        return makeAction([{ op: "cycle_string", field: id, options: [...options], ...scopeTag }]);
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
          ...scopeTag,
        });
      };
      return [stateProxy, fn as unknown as StateSetter<T>];
    }

    if (Array.isArray(initial) && initial.every((x) => typeof x === "string")) {
      const copy = [...initial];
      this.decls.push({ id, kind: "string_list", initial: copy, ...scopedDeclTag });
      const scopeRemoveTag = keyExpr
        ? { key_expr: keyExpr }
        : indexVar
          ? { scope_index_var: indexVar }
          : {};
      const setter: StringListSetter = {
        push(value: StrInput): LocalActionBinding {
          if (typeof value === "string") {
            return makeAction([{ op: "push_literal", field: id, value, ...scopeTag }]);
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
                ...scopeTag,
                ...(stateB.index_var ? { source_index_var: stateB.index_var } : {}),
                ...(stateB.key_expr ? { source_key_expr: stateB.key_expr } : {}),
              },
            ]);
          }
          throw new StaticEvalError(
            `setList.push(value) expects a string literal or a useUiState("") string binding.`,
          );
        },
        removeAt(index: NumInput): LocalActionBinding {
          return makeRemoveAtOp(id, index, scopeRemoveTag);
        },
        get clear(): LocalActionBinding {
          return makeAction([{ op: "clear_list", field: id, ...scopeTag }]);
        },
        get reset(): LocalActionBinding {
          return makeAction([
            { op: "clear_list", field: id, ...scopeTag },
            ...copy.map(
              (v): LocalStateOp => ({ op: "push_literal", field: id, value: v, ...scopeTag }),
            ),
          ]);
        },
      };
      return [stateProxy, setter as unknown as StateSetter<T>];
    }

    throw new StaticEvalError(
      `Unsupported useUiState() initial value. Supported types: boolean, number, string, string[], plain struct object, or non-empty struct array.`,
    );
  }

  private addStructUiState<T extends object>(
    initialObj: T,
    name?: string,
    options?: AllocUiStateOptions,
  ): [StructStateProxy<T>, StructSetter<T>] {
    const parsed = parseStructInitial(initialObj, `useUiState(${name ? JSON.stringify(name) : "struct"})`);
    const id = this.allocateFieldName(name, options?.scope);
    const structName = this.allocateStructName(id, "");
    const indexVar = options?.loopIndexVar;
    const keyExpr = options?.loopKeyExpr;
    const scopeTag = keyExpr
      ? { key_expr: keyExpr }
      : indexVar
        ? { index_var: indexVar }
        : {};
    const scopedDeclTag = keyExpr
      ? { scoped_by_key: true as const }
      : indexVar
        ? { scoped_by_index: true as const }
        : {};

    this.decls.push({
      id,
      kind: "struct",
      struct_name: structName,
      fields: parsed.fields,
      initial: parsed.initial,
      ...scopedDeclTag,
    });

    const { schema, fieldNames } = buildStructSchemaAndNames(parsed.fields);
    const fieldByName = new Map(parsed.fields.map((f) => [f.name, f]));
    const baseBinding: StateBinding = {
      kind: "state",
      path: [id],
      source: "ui",
      ...scopeTag,
    };
    const proxy = makeStructExpr<StructStateProxy<T>>(baseBinding, schema, fieldNames);

    const setter: StructSetter<T> = {
      setField<K extends keyof T & string>(
        fieldName: K,
        value: StructFieldInput<T[K]>,
      ): LocalActionBinding {
        const field = typeof fieldName === "string" ? fieldByName.get(fieldName) : undefined;
        if (!field) {
          throw new StaticEvalError(
            `Unknown struct field "${String(fieldName)}" on useUiState("${id}"). Available fields: ${parsed.fields.map((f) => f.name).join(", ")}.`,
          );
        }
        const loweredVal = lowerStructFieldValue(
          field,
          value,
          `setField(${JSON.stringify(fieldName)}, ...)`,
        );
        return makeAction([
          {
            op: "set_struct_field",
            field: id,
            struct_field: field.rust_name,
            value_kind: field.kind,
            value: loweredVal,
            ...scopeTag,
          },
        ]);
      },
      toggleField(fieldName: BoolFieldKeys<T>): LocalActionBinding {
        const field = typeof fieldName === "string" ? fieldByName.get(fieldName) : undefined;
        if (!field) {
          throw new StaticEvalError(
            `Unknown struct field "${String(fieldName)}" on useUiState("${id}"). Available fields: ${parsed.fields.map((f) => f.name).join(", ")}.`,
          );
        }
        if (field.kind !== "bool") {
          throw new StaticEvalError(
            `toggleField("${fieldName}") requires a boolean field, but "${fieldName}" has kind "${field.kind}".`,
          );
        }
        return makeAction([
          {
            op: "toggle_struct_field",
            field: id,
            struct_field: field.rust_name,
            ...scopeTag,
          },
        ]);
      },
      get reset(): LocalActionBinding {
        return makeAction([{ op: "reset_struct", field: id, ...scopeTag }]);
      },
    };

    return [proxy, setter];
  }

  private addStructListUiState<Item extends object>(
    initialItems: readonly Item[],
    name?: string,
    options?: AllocUiStateOptions,
  ): [ListExpr<StructStateProxy<Item>>, StructListSetter<Item>] {
    const parsed = parseStructListInitial(
      initialItems,
      `useUiState(${name ? JSON.stringify(name) : "struct_list"})`,
    );
    const id = this.allocateFieldName(name, options?.scope);
    const structName = this.allocateStructName(id, "Item");
    const indexVar = options?.loopIndexVar;
    const keyExpr = options?.loopKeyExpr;
    const scopeTag = keyExpr
      ? { key_expr: keyExpr }
      : indexVar
        ? { index_var: indexVar }
        : {};
    const scopeRemoveTag = keyExpr
      ? { key_expr: keyExpr }
      : indexVar
        ? { scope_index_var: indexVar }
        : {};
    const scopedDeclTag = keyExpr
      ? { scoped_by_key: true as const }
      : indexVar
        ? { scoped_by_index: true as const }
        : {};

    this.decls.push({
      id,
      kind: "struct_list",
      struct_name: structName,
      fields: parsed.fields,
      initial: parsed.initial,
      ...scopedDeclTag,
    });

    const { schema, fieldNames } = buildStructSchemaAndNames(parsed.fields);
    const fieldByName = new Map(parsed.fields.map((f) => [f.name, f]));
    const baseBinding: StateBinding = {
      kind: "state",
      path: [id],
      source: "ui",
      ...scopeTag,
    };
    const listExpr = makeListExpr<StructStateProxy<Item>>(baseBinding, {
      struct: schema,
      fieldNames,
    });

    const setter: StructListSetter<Item> = {
      push(item: { [K in keyof Item]: StructFieldInput<Item[K]> }): LocalActionBinding {
        if (!isPlainStructObject(item)) {
          throw new StaticEvalError(
            `setList.push(item) on useUiState("${id}") expects a plain object providing all struct fields.`,
          );
        }
        const providedKeys = Object.keys(item);
        for (const k of providedKeys) {
          if (!fieldByName.has(k)) {
            throw new StaticEvalError(
              `Unknown struct field "${k}" in push() on useUiState("${id}"). Expected fields: ${parsed.fields.map((f) => f.name).join(", ")}.`,
            );
          }
        }
        const loweredFields: Record<string, IrExpr> = {};
        for (const field of parsed.fields) {
          if (!Object.prototype.hasOwnProperty.call(item, field.name)) {
            throw new StaticEvalError(
              `Missing required field "${field.name}" in push() on useUiState("${id}").`,
            );
          }
          loweredFields[field.rust_name] = lowerStructFieldValue(
            field,
            (item as Record<string, unknown>)[field.name],
            `push() on useUiState("${id}")`,
          );
        }
        return makeAction([
          {
            op: "push_struct",
            field: id,
            fields: loweredFields,
            ...scopeTag,
          },
        ]);
      },
      updateAt(
        index: NumInput,
        patch: Partial<{ [K in keyof Item]: StructFieldInput<Item[K]> }>,
      ): LocalActionBinding {
        const loweredIndex = lowerStructListIndex(
          index,
          `updateAt(index, patch) on useUiState("${id}")`,
        );
        if (!isPlainStructObject(patch)) {
          throw new StaticEvalError(
            `updateAt(index, patch) on useUiState("${id}") expects a non-empty plain patch object.`,
          );
        }
        const loweredFields: Record<string, IrExpr> = {};
        for (const [k, rawVal] of Object.entries(patch)) {
          if (rawVal === undefined) continue;
          const field = fieldByName.get(k);
          if (!field) {
            throw new StaticEvalError(
              `Unknown struct field "${k}" in updateAt() on useUiState("${id}"). Expected fields: ${parsed.fields.map((f) => f.name).join(", ")}.`,
            );
          }
          loweredFields[field.rust_name] = lowerStructFieldValue(
            field,
            rawVal,
            `updateAt() on useUiState("${id}")`,
          );
        }
        if (Object.keys(loweredFields).length === 0) {
          throw new StaticEvalError(
            `updateAt(index, patch) on useUiState("${id}") requires at least one defined field in patch.`,
          );
        }
        return makeAction([
          {
            op: "update_struct_at",
            field: id,
            index: loweredIndex,
            fields: loweredFields,
            ...scopeTag,
          },
        ]);
      },
      toggleAt(index: NumInput, fieldName: BoolFieldKeys<Item>): LocalActionBinding {
        const loweredIndex = lowerStructListIndex(
          index,
          `toggleAt(index, ${JSON.stringify(fieldName)}) on useUiState("${id}")`,
        );
        const field = typeof fieldName === "string" ? fieldByName.get(fieldName) : undefined;
        if (!field) {
          throw new StaticEvalError(
            `Unknown struct field "${String(fieldName)}" in toggleAt() on useUiState("${id}"). Available fields: ${parsed.fields.map((f) => f.name).join(", ")}.`,
          );
        }
        if (field.kind !== "bool") {
          throw new StaticEvalError(
            `toggleAt(..., "${fieldName}") requires a boolean field, but "${fieldName}" has kind "${field.kind}".`,
          );
        }
        return makeAction([
          {
            op: "toggle_struct_at",
            field: id,
            index: loweredIndex,
            struct_field: field.rust_name,
            ...scopeTag,
          },
        ]);
      },
      removeAt(index: NumInput): LocalActionBinding {
        return makeRemoveAtOp(id, index, scopeRemoveTag);
      },
      get clear(): LocalActionBinding {
        return makeAction([{ op: "clear_list", field: id, ...scopeTag }]);
      },
      get reset(): LocalActionBinding {
        return makeAction([{ op: "reset_struct_list", field: id, ...scopeTag }]);
      },
    };

    return [listExpr, setter];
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
  public addUiState<Item extends LocalStructConstraint<Item>>(
    initial: readonly Item[],
    name?: string,
    options?: AllocUiStateOptions,
  ): [ListExpr<StructStateProxy<Item>>, StructListSetter<Item>];
  public addUiState<T extends LocalStructConstraint<T>>(
    initial: T,
    name?: string,
    options?: AllocUiStateOptions,
  ): [StructStateProxy<T>, StructSetter<T>];
  public addUiState<T extends UiStateInitial>(
    initial: T,
    name?: string,
    options?: AllocUiStateOptions,
  ): [UiStateExpr<T>, StateSetter<T>];
  public addUiState(
    initial: UiStateInitial,
    name?: string,
    options?: AllocUiStateOptions,
  ): [unknown, unknown] {
    if (
      typeof initial === "boolean" ||
      typeof initial === "number" ||
      typeof initial === "string"
    ) {
      const [rawState, setter] = this.allocState(initial, name, options);
      const binding = extractBinding(rawState)!;
      if (typeof initial === "boolean") return [makeBoolExpr(binding), setter];
      if (typeof initial === "number") return [makeNumExpr(binding), setter];
      return [makeStrExpr(binding), setter];
    }
    if (Array.isArray(initial)) {
      if (initial.every((x) => typeof x === "string")) {
        const [rawState, setter] = this.allocState(initial as readonly string[], name, options);
        const binding = extractBinding(rawState)!;
        return [makeListExpr<string>(binding, "str"), setter];
      }
      return this.addStructListUiState(initial as readonly LocalStructRecord[], name, options);
    }
    if (isPlainStructObject(initial)) {
      return this.addStructUiState(initial as LocalStructRecord, name, options);
    }
    throw new StaticEvalError(
      `Unsupported useUiState() initial value. Supported types: boolean, number, string, string[], plain struct object, or non-empty struct array.`,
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
