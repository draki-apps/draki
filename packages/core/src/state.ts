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
  autostart,
  batch,
  clipboard,
  dialog,
  blur,
  focus,
  focusNext,
  focusPrevious,
  notify,
  opener,
  pluginEffect,
  screenshot,
  secretStore,
  snapToEnd,
  updater,
  windows,
  type BatchableAction,
  type DialogFileOptions,
  type DialogMessageBodyOptions,
  type DialogMessageButtons,
  type DialogMessageLevel,
  type DialogMessageOptions,
  type EffectArgInput,
  type OpenWindowOptions,
} from "./state/effects.ts";
import {
  makeAction,
  makeSetterBinding,
  toSnakeFieldName,
  type BoolFieldKeys,
  type BoolSetter,
  type InferFieldFromSchema,
  type InferStructFromSchema,
  type LocalStructConstraint,
  type LocalStructFieldConstraint,
  type LocalStructFieldSchema,
  type LocalStructFieldValue,
  type LocalStructPrimitiveSchema,
  type LocalStructRecord,
  type LocalStructSchemaDef,
  type NumberSetter,
  type StateSetter,
  type StringListSetter,
  type StringSetter,
  type StructFieldAtPath,
  type StructFieldExpr,
  type StructFieldInput,
  type StructFieldPath,
  type StructInputObject,
  type StructListSetter,
  type StructPatchInput,
  type StructSetter,
  type StructStateProxy,
  type UiStateInitial,
  type UiStateOptions,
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
  type LocalStructInitialRecord,
  type LocalStructInitialValue,
  type NestedStructFieldUpdate,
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

/**
 * Identity helper preserving exact literal field kinds for `useUiState(..., { schema })`
 * without requiring manual `as const` assertions.
 */
export function structSchema<const S extends LocalStructSchemaDef>(schema: S): S {
  return schema;
}

export {
  autostart,
  batch,
  clipboard,
  dialog,
  blur,
  focus,
  focusNext,
  focusPrevious,
  notify,
  opener,
  pluginEffect,
  screenshot,
  secretStore,
  snapToEnd,
  updater,
  windows,
  type BatchableAction,
  type BoolFieldKeys,
  type BoolSetter,
  type DialogFileOptions,
  type DialogMessageBodyOptions,
  type DialogMessageButtons,
  type DialogMessageLevel,
  type DialogMessageOptions,
  type EffectArgInput,
  type InferFieldFromSchema,
  type InferStructFromSchema,
  type LocalStructConstraint,
  type LocalStructFieldConstraint,
  type LocalStructFieldSchema,
  type LocalStructFieldValue,
  type LocalStructPrimitiveSchema,
  type LocalStructRecord,
  type LocalStructSchemaDef,
  type NumberSetter,
  type OpenWindowOptions,
  type StateSetter,
  type StringListSetter,
  type StringSetter,
  type StructFieldAtPath,
  type StructFieldExpr,
  type StructFieldInput,
  type StructFieldPath,
  type StructInputObject,
  type StructListSetter,
  type StructPatchInput,
  type StructSetter,
  type StructStateProxy,
  type UiStateInitial,
  type UiStateOptions,
};

export interface AllocUiStateOptions {
  scope?: ComponentScopeFrame;
  loopIndexVar?: string;
  loopKeyExpr?: IrExpr;
  schema?: LocalStructSchemaDef;
}

const MAX_STRUCT_NESTING_DEPTH = 6;

const VALID_PRIMITIVE_SCHEMAS: Readonly<Record<string, LocalStructFieldKind>> = {
  bool: "bool",
  int: "int",
  float: "float",
  string: "string",
  "string[]": "string_list",
  string_list: "string_list",
};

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

function cloneStructFields(fields: readonly LocalStructField[]): LocalStructField[] {
  return fields.map((f) => ({
    name: f.name,
    rust_name: f.rust_name,
    kind: f.kind,
    ...(f.struct_name ? { struct_name: f.struct_name } : {}),
    ...(f.struct_fields ? { struct_fields: cloneStructFields(f.struct_fields) } : {}),
  }));
}

function mergeStructFieldDefs(
  targetFields: LocalStructField[],
  elemFields: readonly LocalStructField[],
  label: string,
  prevRows?: readonly LocalStructInitialRecord[],
  elemRow?: LocalStructInitialRecord,
): void {
  if (elemFields.length !== targetFields.length) {
    throw new StaticEvalError(
      `${label} has mismatched keys (${elemFields.map((f) => f.name).join(", ")}); expected keys matching (${targetFields.map((f) => f.name).join(", ")}).`,
    );
  }
  const elemByName = new Map(elemFields.map((f) => [f.name, f]));
  for (const targetField of targetFields) {
    const elemField = elemByName.get(targetField.name);
    if (!elemField) {
      throw new StaticEvalError(
        `${label} is missing required field "${targetField.name}".`,
      );
    }
    if (elemField.kind === targetField.kind) {
      if (targetField.kind === "struct") {
        mergeStructFieldDefs(
          targetField.struct_fields!,
          elemField.struct_fields!,
          `${label}.${targetField.name}`,
          prevRows
            ?.map((r) => r[targetField.rust_name])
            .filter((v): v is LocalStructInitialRecord => isPlainStructObject(v)),
          elemRow && isPlainStructObject(elemRow[targetField.rust_name])
            ? (elemRow[targetField.rust_name] as LocalStructInitialRecord)
            : undefined,
        );
      } else if (targetField.kind === "struct_list") {
        const nestedRowsOf = (row: LocalStructInitialRecord | undefined): LocalStructInitialRecord[] => {
          if (!row) return [];
          const value = row[targetField.rust_name];
          if (!Array.isArray(value)) return [];
          return value.filter((item): item is LocalStructInitialRecord => isPlainStructObject(item));
        };
        const nestedPrev = prevRows?.flatMap((row) => nestedRowsOf(row));
        const nestedCurrent = nestedRowsOf(elemRow);
        mergeStructFieldDefs(
          targetField.struct_fields!,
          elemField.struct_fields!,
          `${label}.${targetField.name}[]`,
          nestedPrev,
          nestedCurrent.length > 0 ? nestedCurrent[nestedCurrent.length - 1] : undefined,
        );
      }
      continue;
    }

    if (
      (targetField.kind === "int" && elemField.kind === "float") ||
      (targetField.kind === "float" && elemField.kind === "int")
    ) {
      targetField.kind = "float";
      continue;
    }

    // Allow an empty array `[]` in one element to unify with a non-empty `struct_list` in another.
    if (
      targetField.kind === "struct_list" &&
      elemField.kind === "string_list" &&
      elemRow &&
      Array.isArray(elemRow[targetField.rust_name]) &&
      (elemRow[targetField.rust_name] as unknown[]).length === 0
    ) {
      continue;
    }
    if (
      targetField.kind === "string_list" &&
      elemField.kind === "struct_list" &&
      elemField.struct_fields &&
      prevRows !== undefined &&
      prevRows.every(
        (r) => Array.isArray(r[targetField.rust_name]) && (r[targetField.rust_name] as unknown[]).length === 0,
      )
    ) {
      targetField.kind = "struct_list";
      targetField.struct_fields = cloneStructFields(elemField.struct_fields);
      continue;
    }

    throw new StaticEvalError(
      `${label}.${targetField.name} has incompatible type "${elemField.kind}"; expected "${targetField.kind}".`,
    );
  }
}

function classifyStructFieldValue(
  value: unknown,
  fieldPath: string,
  depth: number,
  ancestors: Set<object>,
): {
  kind: LocalStructFieldKind;
  cloned: LocalStructInitialValue;
  struct_fields?: LocalStructField[];
} {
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
  if (Array.isArray(value)) {
    if (value.every((item) => typeof item === "string")) {
      return { kind: "string_list", cloned: [...value] };
    }
    if (value.length > 0 && isPlainStructObject(value[0])) {
      if (ancestors.has(value)) {
        throw new StaticEvalError(
          `Circular reference detected in useUiState() struct list field "${fieldPath}".`,
        );
      }
      ancestors.add(value);
      try {
        const nestedList = parseStructListInitial(value, fieldPath, depth + 1, ancestors);
        return {
          kind: "struct_list",
          cloned: nestedList.initial,
          struct_fields: nestedList.fields,
        };
      } finally {
        ancestors.delete(value);
      }
    }
    throw new StaticEvalError(
      `Unsupported useUiState() struct array field "${fieldPath}". Supported array field types: string[] or plain struct[].`,
    );
  }
  if (isPlainStructObject(value)) {
    const nested = parseStructInitial(value, fieldPath, depth + 1, ancestors);
    return {
      kind: "struct",
      cloned: nested.initial,
      struct_fields: nested.fields,
    };
  }
  throw new StaticEvalError(
    `Unsupported useUiState() struct field "${fieldPath}". Supported field types: boolean, finite number, string, string[], plain struct object, or plain struct[].`,
  );
}

function parseStructInitial(
  obj: unknown,
  label: string,
  depth = 0,
  ancestors: Set<object> = new Set(),
): { fields: LocalStructField[]; initial: LocalStructInitialRecord } {
  if (!isPlainStructObject(obj)) {
    throw new StaticEvalError(
      `${label} expects a non-empty plain struct object with boolean, number, string, string[], or nested struct fields.`,
    );
  }
  if (ancestors.has(obj)) {
    throw new StaticEvalError(
      `Circular reference detected in useUiState() struct "${label}".`,
    );
  }
  if (depth > MAX_STRUCT_NESTING_DEPTH) {
    throw new StaticEvalError(
      `Maximum struct nesting depth (${MAX_STRUCT_NESTING_DEPTH}) exceeded in useUiState() field "${label}".`,
    );
  }
  const entries = Object.entries(obj);
  if (entries.length === 0) {
    throw new StaticEvalError(
      `${label} cannot be an empty object; define at least one typed field.`,
    );
  }

  ancestors.add(obj);
  try {
    const fields: LocalStructField[] = [];
    const initial: LocalStructInitialRecord = {};
    const seenRustNames = new Set<string>();
    for (const [rawName, rawVal] of entries) {
      const rustName = toSnakeFieldName(rawName);
      if (seenRustNames.has(rustName)) {
        throw new StaticEvalError(
          `Duplicate normalized struct field "${rustName}" in ${label} (from "${rawName}").`,
        );
      }
      seenRustNames.add(rustName);
      const { kind, cloned, struct_fields } = classifyStructFieldValue(
        rawVal,
        `${label}.${rawName}`,
        depth,
        ancestors,
      );
      fields.push({
        name: rawName,
        rust_name: rustName,
        kind,
        ...(struct_fields ? { struct_fields } : {}),
      });
      initial[rustName] = cloned;
    }
    return { fields, initial };
  } finally {
    ancestors.delete(obj);
  }
}

function parseStructListInitial(
  items: readonly unknown[],
  label: string,
  depth = 0,
  ancestors: Set<object> = new Set(),
): { fields: LocalStructField[]; initial: LocalStructInitialRecord[] } {
  if (items.length === 0) {
    throw new StaticEvalError(
      `${label} struct list initial value must be a non-empty array of plain struct objects (or pass { schema: { ... } }).`,
    );
  }
  const first = parseStructInitial(items[0], `${label}[0]`, depth, ancestors);
  const fields = cloneStructFields(first.fields);
  const initial: LocalStructInitialRecord[] = [first.initial];

  for (let i = 1; i < items.length; i++) {
    const elem = items[i];
    if (!isPlainStructObject(elem)) {
      throw new StaticEvalError(
        `${label}[${i}] must be a plain struct object matching ${label}[0].`,
      );
    }
    const parsedElem = parseStructInitial(elem, `${label}[${i}]`, depth, ancestors);
    mergeStructFieldDefs(fields, parsedElem.fields, `${label}[${i}]`, initial, parsedElem.initial);
    initial.push(parsedElem.initial);
  }

  return { fields, initial };
}

function parseStructSchema(
  schemaDef: unknown,
  label: string,
  depth = 0,
  ancestors: Set<object> = new Set(),
): LocalStructField[] {
  if (!isPlainStructObject(schemaDef)) {
    throw new StaticEvalError(
      `${label} schema must be a non-empty plain object mapping field names to types ("bool" | "int" | "float" | "string" | "string[]" | nested schema object | [nested schema]).`,
    );
  }
  if (ancestors.has(schemaDef)) {
    throw new StaticEvalError(
      `Circular reference detected in useUiState() schema "${label}".`,
    );
  }
  if (depth > MAX_STRUCT_NESTING_DEPTH) {
    throw new StaticEvalError(
      `Maximum struct schema nesting depth (${MAX_STRUCT_NESTING_DEPTH}) exceeded in "${label}".`,
    );
  }
  const entries = Object.entries(schemaDef);
  if (entries.length === 0) {
    throw new StaticEvalError(
      `${label} schema cannot be an empty object; define at least one typed field.`,
    );
  }

  ancestors.add(schemaDef);
  try {
    const fields: LocalStructField[] = [];
    const seenRustNames = new Set<string>();
    for (const [rawName, rawSpec] of entries) {
      const rustName = toSnakeFieldName(rawName);
      if (seenRustNames.has(rustName)) {
        throw new StaticEvalError(
          `Duplicate normalized struct field "${rustName}" in ${label} schema (from "${rawName}").`,
        );
      }
      seenRustNames.add(rustName);

      if (typeof rawSpec === "string") {
        const mapped = VALID_PRIMITIVE_SCHEMAS[rawSpec];
        if (!mapped) {
          throw new StaticEvalError(
            `Invalid schema field kind "${rawSpec}" for "${label}.${rawName}". Expected "bool", "int", "float", "string", "string[]", nested schema object, or [nested schema].`,
          );
        }
        fields.push({ name: rawName, rust_name: rustName, kind: mapped });
        continue;
      }

      if (Array.isArray(rawSpec)) {
        if (rawSpec.length !== 1 || !isPlainStructObject(rawSpec[0])) {
          throw new StaticEvalError(
            `Invalid struct-list schema for "${label}.${rawName}". Expected a single-element array containing a plain schema object, e.g. [{ id: "int", title: "string" }].`,
          );
        }
        if (ancestors.has(rawSpec)) {
          throw new StaticEvalError(
            `Circular reference detected in useUiState() schema "${label}.${rawName}".`,
          );
        }
        ancestors.add(rawSpec);
        try {
          const nestedFields = parseStructSchema(
            rawSpec[0],
            `${label}.${rawName}[]`,
            depth + 1,
            ancestors,
          );
          fields.push({
            name: rawName,
            rust_name: rustName,
            kind: "struct_list",
            struct_fields: nestedFields,
          });
        } finally {
          ancestors.delete(rawSpec);
        }
        continue;
      }

      if (isPlainStructObject(rawSpec)) {
        const nestedFields = parseStructSchema(
          rawSpec,
          `${label}.${rawName}`,
          depth + 1,
          ancestors,
        );
        fields.push({
          name: rawName,
          rust_name: rustName,
          kind: "struct",
          struct_fields: nestedFields,
        });
        continue;
      }

      throw new StaticEvalError(
        `Invalid schema definition for "${label}.${rawName}". Expected "bool", "int", "float", "string", "string[]", nested schema object, or [nested schema].`,
      );
    }
    return fields;
  } finally {
    ancestors.delete(schemaDef);
  }
}

function validateStructInitialAgainstFields(
  obj: unknown,
  fields: readonly LocalStructField[],
  label: string,
  ancestors: Set<object> = new Set(),
): LocalStructInitialRecord {
  if (!isPlainStructObject(obj)) {
    throw new StaticEvalError(
      `${label} must be a plain struct object matching the declared schema.`,
    );
  }
  if (ancestors.has(obj)) {
    throw new StaticEvalError(
      `Circular reference detected in useUiState() initial value "${label}".`,
    );
  }
  const fieldByName = new Map(fields.map((f) => [f.name, f]));
  for (const key of Object.keys(obj)) {
    if (!fieldByName.has(key)) {
      throw new StaticEvalError(
        `Unknown struct field "${key}" in ${label}. Expected schema fields: ${fields.map((f) => f.name).join(", ")}.`,
      );
    }
  }

  ancestors.add(obj);
  try {
    const row: LocalStructInitialRecord = {};
    for (const field of fields) {
      if (!Object.prototype.hasOwnProperty.call(obj, field.name)) {
        throw new StaticEvalError(
          `${label} is missing required schema field "${field.name}".`,
        );
      }
      const val = obj[field.name];
      const fieldLabel = `${label}.${field.name}`;
      if (field.kind === "bool") {
        if (typeof val !== "boolean") {
          throw new StaticEvalError(
            `${fieldLabel} expects a boolean initial value per schema.`,
          );
        }
        row[field.rust_name] = val;
      } else if (field.kind === "int") {
        if (typeof val !== "number" || !Number.isFinite(val) || !Number.isInteger(val)) {
          throw new StaticEvalError(
            `${fieldLabel} expects a finite integer initial value per "int" schema.`,
          );
        }
        row[field.rust_name] = val;
      } else if (field.kind === "float") {
        if (typeof val !== "number" || !Number.isFinite(val)) {
          throw new StaticEvalError(
            `${fieldLabel} expects a finite numeric initial value per "float" schema.`,
          );
        }
        row[field.rust_name] = val;
      } else if (field.kind === "string") {
        if (typeof val !== "string") {
          throw new StaticEvalError(
            `${fieldLabel} expects a string initial value per schema.`,
          );
        }
        row[field.rust_name] = val;
      } else if (field.kind === "string_list") {
        if (!Array.isArray(val) || !val.every((item) => typeof item === "string")) {
          throw new StaticEvalError(
            `${fieldLabel} expects a string[] initial value per schema.`,
          );
        }
        row[field.rust_name] = [...val];
      } else if (field.kind === "struct") {
        row[field.rust_name] = validateStructInitialAgainstFields(
          val,
          field.struct_fields ?? [],
          fieldLabel,
          ancestors,
        );
      } else {
        // struct_list
        if (!Array.isArray(val)) {
          throw new StaticEvalError(
            `${fieldLabel} expects an array of plain struct objects per schema.`,
          );
        }
        if (ancestors.has(val)) {
          throw new StaticEvalError(
            `Circular reference detected in useUiState() initial value "${fieldLabel}".`,
          );
        }
        ancestors.add(val);
        try {
          row[field.rust_name] = val.map((item, idx) =>
            validateStructInitialAgainstFields(
              item,
              field.struct_fields ?? [],
              `${fieldLabel}[${idx}]`,
              ancestors,
            ),
          );
        } finally {
          ancestors.delete(val);
        }
      }
    }
    return row;
  } finally {
    ancestors.delete(obj);
  }
}

function resolveStructFieldPath(
  fields: readonly LocalStructField[],
  rawPath: unknown,
  label: string,
): { field: LocalStructField; rustPath: string[]; dottedRustPath: string } {
  if (typeof rawPath !== "string" || rawPath.length === 0) {
    throw new StaticEvalError(
      `Invalid struct field path ${JSON.stringify(rawPath)} on ${label}.`,
    );
  }
  const segments = rawPath.split(".");
  if (segments.some((s) => s.length === 0)) {
    throw new StaticEvalError(
      `Invalid struct field path "${rawPath}" on ${label}: path segments cannot be empty.`,
    );
  }

  let currentFields: readonly LocalStructField[] = fields;
  const rustPath: string[] = [];
  let matched: LocalStructField | undefined;

  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    const field = currentFields.find((f) => f.name === seg);
    if (!field) {
      const prefix = i > 0 ? `${segments.slice(0, i).join(".")}.` : "";
      throw new StaticEvalError(
        `Unknown struct field "${prefix}${seg}" on ${label}. Available fields: ${currentFields.map((f) => f.name).join(", ")}.`,
      );
    }
    rustPath.push(field.rust_name);
    if (i < segments.length - 1) {
      if (field.kind !== "struct" || !field.struct_fields) {
        throw new StaticEvalError(
          `Cannot access nested path "${rawPath}" on ${label}: field "${segments.slice(0, i + 1).join(".")}" has kind "${field.kind}", not "struct".`,
        );
      }
      currentFields = field.struct_fields;
    } else {
      matched = field;
    }
  }

  return {
    field: matched!,
    rustPath,
    dottedRustPath: rustPath.join("."),
  };
}

function buildStructSchemaAndNames(fields: readonly LocalStructField[]): {
  schema: StructSchema;
  fieldNames: Record<string, string>;
} {
  const schema: Record<string, StructFieldKind> = {};
  const fieldNames: Record<string, string> = {};
  for (const f of fields) {
    if (f.kind === "struct" && f.struct_fields) {
      const nested = buildStructSchemaAndNames(f.struct_fields);
      schema[f.name] = { struct: nested.schema, fieldNames: nested.fieldNames };
    } else if (f.kind === "struct_list" && f.struct_fields) {
      const nested = buildStructSchemaAndNames(f.struct_fields);
      schema[f.name] = { listStruct: nested.schema, fieldNames: nested.fieldNames };
    } else {
      schema[f.name] =
        f.kind === "bool"
          ? "bool"
          : f.kind === "int" || f.kind === "float"
            ? "num"
            : f.kind === "string"
              ? "str"
              : "list_str";
    }
    fieldNames[f.name] = f.rust_name;
  }
  return { schema, fieldNames };
}

function lowerStructObjectLiteral(
  structFields: readonly LocalStructField[],
  value: Record<string, unknown>,
  label: string,
  ancestors: Set<object>,
): Record<string, IrExpr> {
  if (ancestors.has(value)) {
    throw new StaticEvalError(`Circular reference detected in ${label}.`);
  }
  const fieldByName = new Map(structFields.map((f) => [f.name, f]));
  for (const k of Object.keys(value)) {
    if (!fieldByName.has(k)) {
      throw new StaticEvalError(
        `Unknown struct field "${k}" in ${label}. Expected fields: ${structFields.map((f) => f.name).join(", ")}.`,
      );
    }
  }
  ancestors.add(value);
  try {
    const loweredFields: Record<string, IrExpr> = {};
    for (const field of structFields) {
      if (!Object.prototype.hasOwnProperty.call(value, field.name)) {
        throw new StaticEvalError(
          `Missing required field "${field.name}" in ${label}.`,
        );
      }
      loweredFields[field.rust_name] = lowerStructFieldValue(
        field,
        value[field.name],
        label,
        ancestors,
      );
    }
    return loweredFields;
  } finally {
    ancestors.delete(value);
  }
}

function lowerStructFieldValue(
  field: LocalStructField,
  value: unknown,
  label: string,
  ancestors: Set<object> = new Set(),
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
  if (field.kind === "string_list") {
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
  if (field.kind === "struct") {
    const binding = extractBinding(value);
    if (binding) {
      const kind = getSymbolicExprKind(value);
      if (kind !== undefined && kind !== "struct") {
        throw new StaticEvalError(
          `${label} expects a plain struct object or symbolic struct expression for "${field.name}", got "${String(kind)}" expression.`,
        );
      }
      return toIrExpr(value);
    }
    if (isPlainStructObject(value)) {
      const lowered = lowerStructObjectLiteral(
        field.struct_fields ?? [],
        value,
        `${label} (field "${field.name}")`,
        ancestors,
      );
      return {
        kind: "literal_struct",
        ...(field.struct_name ? { struct_name: field.struct_name } : {}),
        fields: lowered,
      };
    }
    throw new StaticEvalError(
      `${label} expects a plain struct object or symbolic struct expression for "${field.name}".`,
    );
  }
  // struct_list
  const binding = extractBinding(value);
  if (binding) {
    const kind = getSymbolicExprKind(value);
    if (kind !== undefined && kind !== "list") {
      throw new StaticEvalError(
        `${label} expects a struct[] literal or symbolic list expression for "${field.name}", got "${String(kind)}" expression.`,
      );
    }
    return toIrExpr(value);
  }
  if (Array.isArray(value)) {
    if (ancestors.has(value)) {
      throw new StaticEvalError(`Circular reference detected in ${label} (field "${field.name}").`);
    }
    ancestors.add(value);
    try {
      const items = value.map((elem, idx) => {
        if (!isPlainStructObject(elem)) {
          throw new StaticEvalError(
            `${label} expects plain struct objects inside "${field.name}[${idx}]".`,
          );
        }
        return lowerStructObjectLiteral(
          field.struct_fields ?? [],
          elem,
          `${label} (field "${field.name}[${idx}]")`,
          ancestors,
        );
      });
      return {
        kind: "literal_struct_list",
        ...(field.struct_name ? { struct_name: field.struct_name } : {}),
        items,
      };
    } finally {
      ancestors.delete(value);
    }
  }
  throw new StaticEvalError(
    `${label} expects a struct[] literal or symbolic struct list expression for "${field.name}".`,
  );
}

export function normalizeUiStateArgs(
  nameOrOptions?: string | UiStateOptions,
): { name?: string; schema?: LocalStructSchemaDef } {
  if (nameOrOptions === undefined) return {};
  if (typeof nameOrOptions === "string") return { name: nameOrOptions };
  if (!isPlainStructObject(nameOrOptions)) {
    throw new StaticEvalError(
      `useUiState() 2nd argument must be a string field name or an options object { name?, schema? }.`,
    );
  }
  for (const key of Object.keys(nameOrOptions)) {
    if (key !== "name" && key !== "schema") {
      throw new StaticEvalError(
        `Unknown useUiState() option "${key}". Supported options: name, schema.`,
      );
    }
  }
  const { name, schema } = nameOrOptions as { name?: unknown; schema?: unknown };
  if (name !== undefined && typeof name !== "string") {
    throw new StaticEvalError(`useUiState() option "name" must be a string.`);
  }
  return {
    ...(name !== undefined ? { name } : {}),
    ...(schema !== undefined ? { schema: schema as LocalStructSchemaDef } : {}),
  };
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

  private allocateUniqueStructName(base: string): string {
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

  private allocateStructName(id: string, suffix: "" | "Item"): string {
    return this.allocateUniqueStructName(`Ui${toPascalCase(id)}${suffix}`);
  }

  private assignNestedStructNames(parentStructName: string, fields: LocalStructField[]): void {
    for (const f of fields) {
      if (f.kind === "struct" && f.struct_fields) {
        f.struct_name = this.allocateUniqueStructName(
          `${parentStructName}${toPascalCase(f.rust_name)}`,
        );
        this.assignNestedStructNames(f.struct_name, f.struct_fields);
      } else if (f.kind === "struct_list" && f.struct_fields) {
        f.struct_name = this.allocateUniqueStructName(
          `${parentStructName}${toPascalCase(f.rust_name)}Item`,
        );
        this.assignNestedStructNames(f.struct_name, f.struct_fields);
      }
    }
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

  public promoteNumberToFloat(fieldOrPath: string | readonly string[]): void {
    const path = typeof fieldOrPath === "string" ? [fieldOrPath] : fieldOrPath;
    if (path.length === 0) return;
    const found = this.decls.find((d) => d.id === path[0]);
    if (!found) return;
    if (path.length === 1) {
      if (found.kind === "int") {
        (found as { kind: "float" | "int" }).kind = "float";
      }
      return;
    }
    if (found.kind !== "struct") return;
    let fields: readonly LocalStructField[] = found.fields;
    for (let i = 1; i < path.length; i++) {
      const seg = path[i]!;
      const f = fields.find((cand) => cand.name === seg || cand.rust_name === seg);
      if (!f) return;
      if (i === path.length - 1) {
        if (f.kind === "int") {
          (f as { kind: LocalStructField["kind"] }).kind = "float";
        }
        return;
      }
      if (f.kind !== "struct" || !f.struct_fields) return;
      fields = f.struct_fields;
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
          const stateBinding =
            binding?.kind === "state"
              ? binding
              : binding?.kind === "expr" && binding.expr.kind === "state"
                ? binding.expr
                : null;
          if (stateBinding && stateBinding.path.length === 1) {
            return makeAction([
              {
                op: "push_from",
                field: id,
                source_field: stateBinding.path[0]!,
                trim: true,
                skip_empty: true,
                ...scopeTag,
                ...(stateBinding.source === "data" ? { source: "data" as const } : {}),
                ...(stateBinding.index_var ? { source_index_var: stateBinding.index_var } : {}),
                ...(stateBinding.key_expr ? { source_key_expr: stateBinding.key_expr } : {}),
              },
            ]);
          }
          throw new StaticEvalError(
            `setList.push(value) expects a string literal or a useUiState("") / model string binding.`,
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
    const label = `useUiState(${name ? JSON.stringify(name) : "struct"})`;
    let fields: LocalStructField[];
    let initial: LocalStructInitialRecord;
    if (options?.schema !== undefined) {
      fields = parseStructSchema(options.schema, label);
      initial = validateStructInitialAgainstFields(initialObj, fields, label);
    } else {
      const parsed = parseStructInitial(initialObj, label);
      fields = parsed.fields;
      initial = parsed.initial;
    }
    const id = this.allocateFieldName(name, options?.scope);
    const structName = this.allocateStructName(id, "");
    this.assignNestedStructNames(structName, fields);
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
      fields,
      initial,
      ...scopedDeclTag,
    });

    const { schema, fieldNames } = buildStructSchemaAndNames(fields);
    const baseBinding: StateBinding = {
      kind: "state",
      path: [id],
      source: "ui",
      ...scopeTag,
    };
    const proxy = makeStructExpr<StructStateProxy<T>>(baseBinding, schema, fieldNames);
    const rootStructField: LocalStructField = {
      name: id,
      rust_name: id,
      kind: "struct",
      struct_name: structName,
      struct_fields: fields,
    };

    const setter: StructSetter<T> = {
      setField<P extends StructFieldPath<T>>(
        fieldName: P,
        value: StructFieldInput<StructFieldAtPath<T, P>>,
      ): LocalActionBinding {
        const resolved = resolveStructFieldPath(fields, fieldName, `useUiState("${id}")`);
        const loweredVal = lowerStructFieldValue(
          resolved.field,
          value,
          `setField(${JSON.stringify(fieldName)}, ...)`,
        );
        return makeAction([
          {
            op: "set_struct_field",
            field: id,
            struct_field: resolved.dottedRustPath,
            ...(resolved.rustPath.length > 1 ? { field_path: resolved.rustPath } : {}),
            value_kind: resolved.field.kind,
            value: loweredVal,
            ...scopeTag,
          },
        ]);
      },
      toggleField(fieldName: BoolFieldKeys<T>): LocalActionBinding {
        const resolved = resolveStructFieldPath(fields, fieldName, `useUiState("${id}")`);
        if (resolved.field.kind !== "bool") {
          throw new StaticEvalError(
            `toggleField("${String(fieldName)}") requires a boolean field, but "${String(fieldName)}" has kind "${resolved.field.kind}".`,
          );
        }
        return makeAction([
          {
            op: "toggle_struct_field",
            field: id,
            struct_field: resolved.dottedRustPath,
            ...(resolved.rustPath.length > 1 ? { field_path: resolved.rustPath } : {}),
            ...scopeTag,
          },
        ]);
      },
      set(value: StructInputObject<T> | StructStateProxy<T>): LocalActionBinding {
        const loweredVal = lowerStructFieldValue(
          rootStructField,
          value,
          `set() on useUiState("${id}")`,
        );
        return makeAction([
          {
            op: "set_struct",
            field: id,
            value: loweredVal,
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
    const label = `useUiState(${name ? JSON.stringify(name) : "struct_list"})`;
    let fields: LocalStructField[];
    let initial: LocalStructInitialRecord[];
    if (options?.schema !== undefined) {
      fields = parseStructSchema(options.schema, label);
      initial = initialItems.map((item, i) =>
        validateStructInitialAgainstFields(item, fields, `${label}[${i}]`),
      );
    } else {
      const parsed = parseStructListInitial(initialItems, label);
      fields = parsed.fields;
      initial = parsed.initial;
    }
    const id = this.allocateFieldName(name, options?.scope);
    const structName = this.allocateStructName(id, "Item");
    this.assignNestedStructNames(structName, fields);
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
      fields,
      initial,
      ...scopedDeclTag,
    });

    const { schema, fieldNames } = buildStructSchemaAndNames(fields);
    const fieldByName = new Map(fields.map((f) => [f.name, f]));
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
      push(item: StructInputObject<Item>): LocalActionBinding {
        if (!isPlainStructObject(item)) {
          throw new StaticEvalError(
            `setList.push(item) on useUiState("${id}") expects a plain object providing all struct fields.`,
          );
        }
        const loweredFields = lowerStructObjectLiteral(
          fields,
          item as Record<string, unknown>,
          `push() on useUiState("${id}")`,
          new Set(),
        );
        return makeAction([
          {
            op: "push_struct",
            field: id,
            fields: loweredFields,
            ...scopeTag,
          },
        ]);
      },
      updateAt(index: NumInput, patch: StructPatchInput<Item>): LocalActionBinding {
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
        const nestedFields: NestedStructFieldUpdate[] = [];
        for (const [k, rawVal] of Object.entries(patch)) {
          if (rawVal === undefined) continue;
          if (k.includes(".")) {
            const resolved = resolveStructFieldPath(
              fields,
              k,
              `updateAt() on useUiState("${id}")`,
            );
            const loweredVal = lowerStructFieldValue(
              resolved.field,
              rawVal,
              `updateAt() on useUiState("${id}")`,
            );
            nestedFields.push({
              field_path: resolved.rustPath,
              struct_field: resolved.dottedRustPath,
              value_kind: resolved.field.kind,
              value: loweredVal,
            });
          } else {
            const field = fieldByName.get(k);
            if (!field) {
              throw new StaticEvalError(
                `Unknown struct field "${k}" in updateAt() on useUiState("${id}"). Expected fields: ${fields.map((f) => f.name).join(", ")}.`,
              );
            }
            loweredFields[field.rust_name] = lowerStructFieldValue(
              field,
              rawVal,
              `updateAt() on useUiState("${id}")`,
            );
          }
        }
        if (Object.keys(loweredFields).length === 0 && nestedFields.length === 0) {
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
            ...(nestedFields.length > 0 ? { nested_fields: nestedFields } : {}),
            ...scopeTag,
          },
        ]);
      },
      setFieldAt<P extends StructFieldPath<Item>>(
        index: NumInput,
        fieldName: P,
        value: StructFieldInput<StructFieldAtPath<Item, P>>,
      ): LocalActionBinding {
        const loweredIndex = lowerStructListIndex(
          index,
          `setFieldAt(index, ${JSON.stringify(fieldName)}, ...) on useUiState("${id}")`,
        );
        const resolved = resolveStructFieldPath(
          fields,
          fieldName,
          `setFieldAt() on useUiState("${id}")`,
        );
        const loweredVal = lowerStructFieldValue(
          resolved.field,
          value,
          `setFieldAt(..., ${JSON.stringify(fieldName)}, ...) on useUiState("${id}")`,
        );
        if (resolved.rustPath.length === 1) {
          return makeAction([
            {
              op: "update_struct_at",
              field: id,
              index: loweredIndex,
              fields: { [resolved.field.rust_name]: loweredVal },
              ...scopeTag,
            },
          ]);
        }
        return makeAction([
          {
            op: "update_struct_at",
            field: id,
            index: loweredIndex,
            fields: {},
            nested_fields: [
              {
                field_path: resolved.rustPath,
                struct_field: resolved.dottedRustPath,
                value_kind: resolved.field.kind,
                value: loweredVal,
              },
            ],
            ...scopeTag,
          },
        ]);
      },
      toggleAt(index: NumInput, fieldName: BoolFieldKeys<Item>): LocalActionBinding {
        const loweredIndex = lowerStructListIndex(
          index,
          `toggleAt(index, ${JSON.stringify(fieldName)}) on useUiState("${id}")`,
        );
        const resolved = resolveStructFieldPath(
          fields,
          fieldName,
          `toggleAt() on useUiState("${id}")`,
        );
        if (resolved.field.kind !== "bool") {
          throw new StaticEvalError(
            `toggleAt(..., "${String(fieldName)}") requires a boolean field, but "${String(fieldName)}" has kind "${resolved.field.kind}".`,
          );
        }
        return makeAction([
          {
            op: "toggle_struct_at",
            field: id,
            index: loweredIndex,
            struct_field: resolved.dottedRustPath,
            ...(resolved.rustPath.length > 1 ? { field_path: resolved.rustPath } : {}),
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

  public addUiState<const S extends LocalStructSchemaDef>(
    initial: readonly InferStructFromSchema<S>[],
    nameOrOptions: { readonly name?: string; readonly schema: S },
    options?: AllocUiStateOptions,
  ): [
    ListExpr<StructStateProxy<InferStructFromSchema<S>>>,
    StructListSetter<InferStructFromSchema<S>>,
  ];
  public addUiState<const S extends LocalStructSchemaDef>(
    initial: InferStructFromSchema<S>,
    nameOrOptions: { readonly name?: string; readonly schema: S },
    options?: AllocUiStateOptions,
  ): [
    StructStateProxy<InferStructFromSchema<S>>,
    StructSetter<InferStructFromSchema<S>>,
  ];
  public addUiState(
    initial: boolean,
    nameOrOptions?: string | { readonly name?: string },
    options?: AllocUiStateOptions,
  ): [BoolExpr, BoolSetter];
  public addUiState(
    initial: number,
    nameOrOptions?: string | { readonly name?: string },
    options?: AllocUiStateOptions,
  ): [NumExpr, NumberSetter];
  public addUiState(
    initial: string,
    nameOrOptions?: string | { readonly name?: string },
    options?: AllocUiStateOptions,
  ): [StrExpr, StringSetter];
  public addUiState(
    initial: readonly string[],
    nameOrOptions?: string | { readonly name?: string },
    options?: AllocUiStateOptions,
  ): [ListExpr<string>, StringListSetter];
  public addUiState<Item extends LocalStructConstraint<Item>>(
    initial: readonly Item[],
    nameOrOptions?: string | { readonly name?: string },
    options?: AllocUiStateOptions,
  ): [ListExpr<StructStateProxy<Item>>, StructListSetter<Item>];
  public addUiState<T extends LocalStructConstraint<T>>(
    initial: T,
    nameOrOptions?: string | { readonly name?: string },
    options?: AllocUiStateOptions,
  ): [StructStateProxy<T>, StructSetter<T>];
  public addUiState<T extends UiStateInitial>(
    initial: T,
    nameOrOptions?: string | UiStateOptions,
    options?: AllocUiStateOptions,
  ): [UiStateExpr<T>, StateSetter<T>];
  public addUiState(
    initial: UiStateInitial,
    nameOrOptions?: string | UiStateOptions,
    options?: AllocUiStateOptions,
  ): [unknown, unknown] {
    const parsedArgs = normalizeUiStateArgs(nameOrOptions);
    const name = parsedArgs.name;
    const schema = parsedArgs.schema ?? options?.schema;
    const mergedOptions: AllocUiStateOptions | undefined =
      schema !== undefined ? { ...options, schema } : options;

    if (schema !== undefined) {
      if (Array.isArray(initial)) {
        return this.addStructListUiState(
          initial as readonly LocalStructRecord[],
          name,
          mergedOptions,
        );
      }
      if (isPlainStructObject(initial)) {
        return this.addStructUiState(initial as LocalStructRecord, name, mergedOptions);
      }
      throw new StaticEvalError(
        `useUiState(..., { schema }) can only be used with a plain struct object or an array of struct objects.`,
      );
    }

    if (
      typeof initial === "boolean" ||
      typeof initial === "number" ||
      typeof initial === "string"
    ) {
      const [rawState, setter] = this.allocState(initial, name, mergedOptions);
      const binding = extractBinding(rawState)!;
      if (typeof initial === "boolean") return [makeBoolExpr(binding), setter];
      if (typeof initial === "number") return [makeNumExpr(binding), setter];
      return [makeStrExpr(binding), setter];
    }
    if (Array.isArray(initial)) {
      if (initial.every((x) => typeof x === "string")) {
        const [rawState, setter] = this.allocState(
          initial as readonly string[],
          name,
          mergedOptions,
        );
        const binding = extractBinding(rawState)!;
        return [makeListExpr<string>(binding, "str"), setter];
      }
      return this.addStructListUiState(
        initial as readonly LocalStructRecord[],
        name,
        mergedOptions,
      );
    }
    if (isPlainStructObject(initial)) {
      return this.addStructUiState(initial as LocalStructRecord, name, mergedOptions);
    }
    throw new StaticEvalError(
      `Unsupported useUiState() initial value. Supported types: boolean, number, string, string[], plain struct object, or struct array (pass { schema } for empty typed arrays).`,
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
