import {
  StaticEvalError,
  toPascalCase,
  toSnakeCase,
  type EffectArgExpr,
  type IrExpr,
  type LocalStateDecl,
  type LocalStateOp,
  type LocalStructField,
  type LocalStructInitialRecord,
  type LocalStructInitialValue,
  type LocalWidgetActionBinding,
} from "@draki/core";
import { assertIdent, escapeRustString, formatFloat } from "./emit/primitives.ts";

type I18nArgHint = "str" | "int" | "num" | "float" | "bool";

function parseI18nTypedKey(rawKey: string): { name: string; hint?: I18nArgHint } {
  const colonIdx = rawKey.lastIndexOf(":");
  if (colonIdx > 0) {
    const suffix = rawKey.slice(colonIdx + 1);
    if (
      suffix === "str" ||
      suffix === "int" ||
      suffix === "num" ||
      suffix === "float" ||
      suffix === "bool"
    ) {
      return { name: rawKey.slice(0, colonIdx), hint: suffix };
    }
  }
  return { name: rawKey };
}

function escapeRustFormatBraces(raw: string): string {
  return raw.replace(/\{/g, "{{").replace(/\}/g, "}}");
}

function emitJsonNumberLiteralExpr(value: number): string {
  if (!Number.isFinite(value)) {
    return `super::__draki_json_string(${escapeRustString(String(value))})`;
  }
  if (Number.isSafeInteger(value)) {
    if (value >= -2_147_483_648 && value <= 2_147_483_647) {
      return Object.is(value, -0) ? "0" : String(value);
    }
    return `${value}_i64`;
  }
  const s = String(value);
  return `${s.includes(".") || s.includes("e") || s.includes("E") ? s : `${s}.0`}_f64`;
}

function formatSetterTemplate(template: string): string {
  return template
    .split("{}")
    .map((part) => escapeRustFormatBraces(part))
    .join("{v}");
}

export interface EmittedMsgPayloadParam {
  name: string;
  type: string;
}

export interface EmittedMsgVariant {
  variantName: string;
  payloadType?: string;
  payloadParams?: EmittedMsgPayloadParam[];
  bodyLines: string[];
  effectExprs: string[];
}

export interface DynamicActionSpecs {
  indexVars?: readonly string[];
  keyExprs?: readonly IrExpr[];
  valueTypes?: readonly string[];
  setExprTypes?: readonly string[];
}

function isIndexScopedDecl(decl: LocalStateDecl): boolean {
  return "scoped_by_index" in decl && decl.scoped_by_index === true;
}

function isKeyScopedDecl(decl: LocalStateDecl): boolean {
  return "scoped_by_key" in decl && decl.scoped_by_key === true;
}

function isScopedDecl(decl: LocalStateDecl): boolean {
  return isIndexScopedDecl(decl) || isKeyScopedDecl(decl);
}

function structFieldRustType(field: LocalStructField): string {
  switch (field.kind) {
    case "bool":
      return "bool";
    case "int":
      return "i32";
    case "float":
      return "f32";
    case "string":
      return "String";
    case "string_list":
      return "Vec<String>";
    case "struct": {
      if (!field.struct_name) {
        throw new StaticEvalError(`Nested struct field "${field.name}" is missing struct_name.`);
      }
      return assertIdent(field.struct_name, "struct");
    }
    case "struct_list": {
      if (!field.struct_name) {
        throw new StaticEvalError(
          `Nested struct_list field "${field.name}" is missing struct_name.`,
        );
      }
      return `Vec<${assertIdent(field.struct_name, "struct")}>`;
    }
  }
}

function emitStructFieldInitialLiteral(
  field: LocalStructField,
  value: LocalStructInitialValue,
): string {
  switch (field.kind) {
    case "bool":
      return String(Boolean(value));
    case "int":
      return `${Math.round(Number(value))}i32`;
    case "float":
      return formatFloat(Number(value));
    case "string":
      return `${escapeRustString(String(value))}.to_string()`;
    case "string_list": {
      const arr = Array.isArray(value) ? (value as string[]) : [];
      if (arr.length === 0) return "Vec::new()";
      return `vec![${arr.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
    }
    case "struct": {
      if (!field.struct_name || !field.struct_fields) {
        throw new StaticEvalError(`Nested struct field "${field.name}" is missing schema metadata.`);
      }
      const rec =
        value && typeof value === "object" && !Array.isArray(value)
          ? (value as LocalStructInitialRecord)
          : undefined;
      return emitStructLiteral(field.struct_name, field.struct_fields, rec);
    }
    case "struct_list": {
      if (!field.struct_name || !field.struct_fields) {
        throw new StaticEvalError(
          `Nested struct_list field "${field.name}" is missing schema metadata.`,
        );
      }
      const rows = Array.isArray(value) ? (value as LocalStructInitialRecord[]) : [];
      if (rows.length === 0) return "Vec::new()";
      return `vec![${rows.map((row) => emitStructLiteral(field.struct_name!, field.struct_fields!, row)).join(", ")}]`;
    }
  }
}

function emitStructFieldZeroLiteral(field: LocalStructField): string {
  switch (field.kind) {
    case "bool":
      return "false";
    case "int":
      return "0i32";
    case "float":
      return "0.0_f32";
    case "string":
      return "String::new()";
    case "string_list":
      return "Vec::new()";
    case "struct": {
      if (!field.struct_name || !field.struct_fields) {
        throw new StaticEvalError(`Nested struct field "${field.name}" is missing schema metadata.`);
      }
      return emitStructLiteral(field.struct_name, field.struct_fields, undefined);
    }
    case "struct_list":
      return "Vec::new()";
  }
}

function emitStructLiteral(
  structName: string,
  fields: readonly LocalStructField[],
  values?: LocalStructInitialRecord,
): string {
  const inits = fields.map((f) => {
    const fIdent = assertIdent(f.rust_name, "struct field");
    const valExpr =
      values && f.rust_name in values
        ? emitStructFieldInitialLiteral(f, values[f.rust_name]!)
        : emitStructFieldZeroLiteral(f);
    return `${fIdent}: ${valExpr}`;
  });
  return `${assertIdent(structName, "struct")} { ${inits.join(", ")} }`;
}

function emitStructDefsRecursive(
  structName: string,
  fields: readonly LocalStructField[],
  emittedStructNames: Set<string>,
  structDefLines: string[],
  initialForDefault?: LocalStructInitialRecord,
): void {
  for (const f of fields) {
    if ((f.kind === "struct" || f.kind === "struct_list") && f.struct_fields) {
      if (!f.struct_name) {
        throw new StaticEvalError(`Nested ${f.kind} field "${f.name}" is missing struct_name.`);
      }
      const childInitial =
        f.kind === "struct" &&
        initialForDefault &&
        typeof initialForDefault[f.rust_name] === "object" &&
        initialForDefault[f.rust_name] !== null &&
        !Array.isArray(initialForDefault[f.rust_name])
          ? (initialForDefault[f.rust_name] as LocalStructInitialRecord)
          : undefined;
      emitStructDefsRecursive(
        f.struct_name,
        f.struct_fields,
        emittedStructNames,
        structDefLines,
        childInitial,
      );
    }
  }
  const structIdent = assertIdent(structName, "struct");
  if (emittedStructNames.has(structIdent)) return;
  emittedStructNames.add(structIdent);
  structDefLines.push(
    "    #[derive(Debug, Clone, PartialEq)]",
    `    pub struct ${structIdent} {`,
    ...fields.map(
      (f) => `        pub ${assertIdent(f.rust_name, "struct field")}: ${structFieldRustType(f)},`,
    ),
    "    }",
    "",
    `    impl Default for ${structIdent} {`,
    "        fn default() -> Self {",
    `            ${emitStructLiteral(structIdent, fields, initialForDefault)}`,
    "        }",
    "    }",
    "",
  );
}

function resolveStructAccessPath(
  structField: string,
  fieldPath?: readonly string[],
  fields?: readonly LocalStructField[],
): string {
  const segments =
    fieldPath && fieldPath.length > 0 ? fieldPath : structField.split(".");
  if (segments.length === 0 || segments.some((s) => s.length === 0)) {
    throw new StaticEvalError(`Invalid struct field path "${structField}".`);
  }
  if (!fields) {
    return segments.map((seg) => assertIdent(toSnakeCase(seg), "struct field")).join(".");
  }
  const rustSegments: string[] = [];
  let current: readonly LocalStructField[] = fields;
  for (let i = 0; i < segments.length; i++) {
    const raw = segments[i]!;
    const snake = toSnakeCase(raw);
    const field = current.find((candidate) => candidate.rust_name === snake || candidate.name === raw || candidate.rust_name === raw);
    if (!field) {
      throw new StaticEvalError(`Unknown struct field "${raw}" in path "${structField}".`);
    }
    rustSegments.push(assertIdent(field.rust_name, "struct field"));
    if (i < segments.length - 1) {
      if (field.kind !== "struct" || !field.struct_fields) {
        throw new StaticEvalError(`Struct field "${raw}" in path "${structField}" is not a nested struct.`);
      }
      current = field.struct_fields;
    }
  }
  return rustSegments.join(".");
}

function structFieldProvided(
  fields: Record<string, unknown>,
  field: Pick<LocalStructField, "name" | "rust_name">,
): boolean {
  return Object.prototype.hasOwnProperty.call(fields, field.rust_name)
    || Object.prototype.hasOwnProperty.call(fields, field.name);
}

function keyExprCanonicalKey(expr: IrExpr): string {
  return JSON.stringify(expr);
}

function emitStringListOrInsertWith(initial: readonly string[]): string {
  if (initial.length === 0) return "or_insert_with(Vec::new)";
  const items = initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
  return `or_insert_with(|| vec![${items}])`;
}

/** Collects all unique loop index variable names referenced by a `LocalStateOp[]` in deterministic order. */
export function collectLocalOpsIndexVars(ops: readonly LocalStateOp[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  const add = (v?: string) => {
    if (v && !seen.has(v)) {
      seen.add(v);
      out.push(v);
    }
  };
  const addEffectArg = (arg: EffectArgExpr) => {
    if (arg.kind === "state") add(arg.index_var);
  };
  for (const op of ops) {
    if (op.op === "remove_at") {
      add(op.scope_index_var);
      add(op.index_var);
    } else if (op.op === "push_from") {
      add(op.index_var);
      add(op.source_index_var);
    } else if (op.op === "clipboard_write") {
      addEffectArg(op.value);
    } else if (op.op === "plugin_effect") {
      for (const a of op.args) addEffectArg(a);
    } else if ("index_var" in op) {
      add(op.index_var);
    }
  }
  return out;
}

/** Collects all unique `key_expr` expressions referenced by a `LocalStateOp[]` in deterministic order. */
export function collectLocalOpsKeyExprs(ops: readonly LocalStateOp[]): IrExpr[] {
  const seen = new Set<string>();
  const out: IrExpr[] = [];
  const add = (expr?: IrExpr) => {
    if (!expr) return;
    const key = keyExprCanonicalKey(expr);
    if (!seen.has(key)) {
      seen.add(key);
      out.push(expr);
    }
  };
  const addEffectArg = (arg: EffectArgExpr) => {
    if (arg.kind === "state") add(arg.key_expr);
  };
  for (const op of ops) {
    if ("key_expr" in op && op.key_expr) {
      add(op.key_expr);
    }
    if (op.op === "push_from") {
      add(op.source_key_expr);
    } else if (op.op === "clipboard_write") {
      addEffectArg(op.value);
    } else if (op.op === "plugin_effect") {
      for (const a of op.args) addEffectArg(a);
    }
  }
  return out;
}

function canonicalizeEffectArg(
  arg: EffectArgExpr,
  idxSlotMap: ReadonlyMap<string, string>,
  keySlotMap: ReadonlyMap<string, string>,
): unknown {
  if (arg.kind === "state") {
    return {
      kind: "state",
      field: arg.field,
      ...(arg.index_var ? { index_var: idxSlotMap.get(arg.index_var) ?? arg.index_var } : {}),
      ...(arg.key_expr
        ? { key_expr: keySlotMap.get(keyExprCanonicalKey(arg.key_expr)) ?? arg.key_expr }
        : {}),
    };
  }
  return arg;
}

function canonicalizeOpsForKey(
  ops: readonly LocalStateOp[],
  idxSlotMap: ReadonlyMap<string, string>,
  keySlotMap: ReadonlyMap<string, string>,
  valueTypes: readonly string[],
  declMap: ReadonlyMap<string, LocalStateDecl>,
): unknown[] {
  let valIdx = 0;
  const mapIdx = (v?: string) => (v ? { index_var: idxSlotMap.get(v) ?? v } : {});
  const mapKey = (k?: IrExpr) =>
    k ? { key_expr: keySlotMap.get(keyExprCanonicalKey(k)) ?? k } : {};

  return ops.map((op) => {
    switch (op.op) {
      case "set_expr": {
        const rustType = valueTypes[valIdx++] ?? op.value_kind;
        return {
          op: "set_expr",
          field: op.field,
          value_kind: op.value_kind,
          rust_type: rustType,
          ...mapIdx(op.index_var),
          ...mapKey(op.key_expr),
        };
      }
      case "set_struct_field": {
        const rustType = valueTypes[valIdx++] ?? op.value_kind;
        return {
          op: "set_struct_field",
          field: op.field,
          struct_field: op.struct_field,
          ...(op.field_path ? { field_path: op.field_path } : {}),
          value_kind: op.value_kind,
          rust_type: rustType,
          ...mapIdx(op.index_var),
          ...mapKey(op.key_expr),
        };
      }
      case "set_struct": {
        const rustType = valueTypes[valIdx++] ?? "struct";
        return {
          op: "set_struct",
          field: op.field,
          rust_type: rustType,
          ...mapIdx(op.index_var),
          ...mapKey(op.key_expr),
        };
      }
      case "push_struct": {
        const decl = declMap.get(op.field);
        const fieldTypes: string[] = [];
        if (decl && decl.kind === "struct_list") {
          for (let i = 0; i < decl.fields.length; i++) {
            fieldTypes.push(valueTypes[valIdx++] ?? decl.fields[i]!.kind);
          }
        }
        return {
          op: "push_struct",
          field: op.field,
          field_types: fieldTypes,
          ...mapIdx(op.index_var),
          ...mapKey(op.key_expr),
        };
      }
      case "update_struct_at": {
        const decl = declMap.get(op.field);
        const indexType = valueTypes[valIdx++] ?? "usize";
        const patchedFields: string[] = [];
        const fieldTypes: string[] = [];
        if (decl && decl.kind === "struct_list") {
          for (const f of decl.fields) {
            if (structFieldProvided(op.fields, f)) {
              patchedFields.push(f.rust_name);
              fieldTypes.push(valueTypes[valIdx++] ?? f.kind);
            }
          }
        }
        const nestedPatches = (op.nested_fields ?? []).map((nf) => ({
          field_path: nf.field_path,
          struct_field: nf.struct_field,
          value_kind: nf.value_kind,
          rust_type: valueTypes[valIdx++] ?? nf.value_kind,
        }));
        return {
          op: "update_struct_at",
          field: op.field,
          index_type: indexType,
          patched_fields: patchedFields,
          field_types: fieldTypes,
          ...(nestedPatches.length > 0 ? { nested_fields: nestedPatches } : {}),
          ...mapIdx(op.index_var),
          ...mapKey(op.key_expr),
        };
      }
      case "toggle_struct_at": {
        const indexType = valueTypes[valIdx++] ?? "usize";
        return {
          op: "toggle_struct_at",
          field: op.field,
          struct_field: op.struct_field,
          ...(op.field_path ? { field_path: op.field_path } : {}),
          index_type: indexType,
          ...mapIdx(op.index_var),
          ...mapKey(op.key_expr),
        };
      }
      case "push_from":
        return {
          op: "push_from",
          field: op.field,
          source_field: op.source_field,
          trim: op.trim,
          skip_empty: op.skip_empty,
          ...mapIdx(op.index_var),
          ...mapKey(op.key_expr),
          ...(op.source_index_var
            ? { source_index_var: idxSlotMap.get(op.source_index_var) ?? op.source_index_var }
            : {}),
          ...(op.source_key_expr
            ? {
                source_key_expr:
                  keySlotMap.get(keyExprCanonicalKey(op.source_key_expr)) ?? op.source_key_expr,
              }
            : {}),
        };
      case "remove_at": {
        const hasIndexExpr =
          op.index_literal === undefined && op.index_var === undefined && op.index_expr !== undefined;
        const indexExprType = hasIndexExpr ? (valueTypes[valIdx++] ?? "usize") : undefined;
        return {
          op: "remove_at",
          field: op.field,
          ...(op.index_literal !== undefined ? { index_literal: op.index_literal } : {}),
          ...mapIdx(op.index_var),
          ...(indexExprType ? { index_expr_type: indexExprType } : {}),
          ...(op.scope_index_var
            ? { scope_index_var: idxSlotMap.get(op.scope_index_var) ?? op.scope_index_var }
            : {}),
          ...mapKey(op.key_expr),
        };
      }
      case "clipboard_write":
        return {
          op: "clipboard_write",
          value: canonicalizeEffectArg(op.value, idxSlotMap, keySlotMap),
        };
      case "plugin_effect":
        return {
          ...op,
          args: op.args.map((a) => canonicalizeEffectArg(a, idxSlotMap, keySlotMap)),
        };
      default:
        return {
          ...op,
          ...("index_var" in op && op.index_var ? mapIdx(op.index_var) : {}),
          ...("key_expr" in op && op.key_expr ? mapKey(op.key_expr) : {}),
        };
    }
  });
}

function sanitizeVariantSeed(raw: string): string {
  return raw.replace(/[^A-Za-z0-9]+/g, "_");
}

function preferredActionVariantName(ops: readonly LocalStateOp[], fallbackIdx: number): string {
  if (ops.length === 1) {
    const only = ops[0]!;
    switch (only.op) {
      case "toggle": return sanitizeVariantSeed(`Toggle_${only.field}`);
      case "inc": return sanitizeVariantSeed(`Inc_${only.field}`);
      case "dec": return sanitizeVariantSeed(`Dec_${only.field}`);
      case "clear_list":
      case "clear_string": return sanitizeVariantSeed(`Clear_${only.field}`);
      case "cycle_string": return sanitizeVariantSeed(`Cycle_${only.field}`);
      case "set_bool":
      case "set_number":
      case "set_string":
      case "set_expr":
      case "set_struct": return sanitizeVariantSeed(`Set_${only.field}`);
      case "set_struct_field": return sanitizeVariantSeed(`Set_${only.field}_${only.struct_field}`);
      case "toggle_struct_field": return sanitizeVariantSeed(`Toggle_${only.field}_${only.struct_field}`);
      case "reset_struct":
      case "reset_struct_list": return sanitizeVariantSeed(`Reset_${only.field}`);
      case "push_struct":
      case "push_literal":
      case "push_from": return sanitizeVariantSeed(`Push_${only.field}`);
      case "update_struct_at": return sanitizeVariantSeed(`Update_${only.field}`);
      case "toggle_struct_at": return sanitizeVariantSeed(`Toggle_${only.field}_${only.struct_field}`);
      case "remove_at": return sanitizeVariantSeed(`Remove_${only.field}`);
      case "clipboard_write": return "Clipboard_write";
      case "clipboard_read": return sanitizeVariantSeed(`Clipboard_read_${only.target_field}`);
      case "widget_focus": return sanitizeVariantSeed(`Focus_${only.target_id}`);
      case "widget_focus_next": return "Focus_next";
      case "widget_focus_previous": return "Focus_previous";
      case "widget_snap_to_end": return sanitizeVariantSeed(`Snap_end_${only.target_id}`);
      case "plugin_effect": return sanitizeVariantSeed(`Plugin_${only.plugin}_${only.command}`);
    }
  }
  if (ops.length > 1) {
    const first = ops[0]!;
    const label =
      "field" in first
        ? first.field
        : "target_field" in first && first.target_field
          ? first.target_field
          : "target_id" in first
            ? first.target_id
            : "plugin" in first
              ? `${first.plugin}_${first.command}`
              : "effect";
    return sanitizeVariantSeed(`Batch_${label}`);
  }
  return `Action${fallbackIdx}`;
}

export class AutoMessageCollector {
  private readonly declMap: Map<string, LocalStateDecl>;
  public readonly variants: EmittedMsgVariant[] = [];
  private readonly dedupKeyToVariant = new Map<string, string>();
  private readonly usedNames = new Set<string>();
  private readonly clipReadVariantByField = new Map<string, string>();
  private readonly pluginResultVariantByField = new Map<string, string>();
  private readonly updateParamSet = new Set<string>();
  public updateNeedsPathname = false;
  public hasAsyncOps = false;
  private readonly messageType: string;

  constructor(
    public readonly decls: readonly LocalStateDecl[],
    messageType = "Message",
  ) {
    this.messageType = assertIdent(messageType, "message enum");
    for (const d of decls) {
      assertIdent(d.id, "state field");
    }
    this.declMap = new Map(decls.map((d) => [d.id, d]));
  }

  public get updateParams(): string[] {
    return Array.from(this.updateParamSet);
  }

  private allocateVariantName(preferred: string): string {
    const sanitized = sanitizeVariantSeed(preferred);
    let clean = toPascalCase(sanitized) || "Action";
    if (/^[0-9]/.test(clean)) {
      clean = `Action${clean}`;
    }
    if (!this.usedNames.has(clean)) {
      this.usedNames.add(clean);
      return clean;
    }
    let idx = 2;
    while (this.usedNames.has(`${clean}${idx}`)) idx += 1;
    const name = `${clean}${idx}`;
    this.usedNames.add(name);
    return name;
  }

  private getDecl(field: string): LocalStateDecl {
    const ident = assertIdent(field, "state field");
    const decl = this.declMap.get(ident);
    if (!decl) {
      throw new StaticEvalError(`Action references unknown useUiState field "${ident}".`);
    }
    return decl;
  }

  private resolveScopedIdxParam(
    field: string,
    indexVar: string | undefined,
    idxSlotMap: ReadonlyMap<string, string>,
  ): string {
    const slot = indexVar ? idxSlotMap.get(indexVar) : undefined;
    if (!slot) {
      throw new StaticEvalError(
        `Loop-scoped useUiState field "${field}" requires an active loop index binding.`,
      );
    }
    return slot;
  }

  private resolveScopedKeyParam(
    field: string,
    keyExpr: IrExpr | undefined,
    keySlotMap: ReadonlyMap<string, string>,
  ): string {
    const slot = keyExpr ? keySlotMap.get(keyExprCanonicalKey(keyExpr)) : undefined;
    if (!slot) {
      throw new StaticEvalError(
        `Key-scoped useUiState field "${field}" requires an active loop key binding.`,
      );
    }
    return slot;
  }

  private resolveScopeAccess(
    field: string,
    decl: LocalStateDecl,
    indexVar: string | undefined,
    keyExpr: IrExpr | undefined,
    idxSlotMap: ReadonlyMap<string, string>,
    keySlotMap: ReadonlyMap<string, string>,
  ):
    | { mode: "none" }
    | { mode: "index" | "key"; getArg: string; entryArg: string; insertArg: string; removeArg: string } {
    if (isKeyScopedDecl(decl)) {
      const slot = this.resolveScopedKeyParam(field, keyExpr, keySlotMap);
      return {
        mode: "key",
        getArg: `${slot}.as_str()`,
        entryArg: `${slot}.clone()`,
        insertArg: `${slot}.clone()`,
        removeArg: `${slot}.as_str()`,
      };
    }
    if (isIndexScopedDecl(decl)) {
      const slot = this.resolveScopedIdxParam(field, indexVar, idxSlotMap);
      return {
        mode: "index",
        getArg: `&${slot}`,
        entryArg: slot,
        insertArg: slot,
        removeArg: `&${slot}`,
      };
    }
    return { mode: "none" };
  }

  private emitEffectArgExpr(
    arg: EffectArgExpr,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
    keySlotMap: ReadonlyMap<string, string> = new Map(),
  ): string {
    switch (arg.kind) {
      case "string":
      case "param":
      case "route_pathname":
        return `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap, keySlotMap)})`;
      case "number":
        return Number.isFinite(arg.value) ? emitJsonNumberLiteralExpr(arg.value) : `"null"`;
      case "boolean":
        return String(arg.value);
      case "state": {
        const field = assertIdent(arg.field, "state field");
        const decl = this.getDecl(field);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          arg.index_var,
          arg.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          if (decl.kind === "bool") {
            return `self.${field}.get(${scope.getArg}).copied().unwrap_or(${decl.initial})`;
          }
          if (decl.kind === "int") {
            return `self.${field}.get(${scope.getArg}).copied().unwrap_or(${Math.round(decl.initial)}i32)`;
          }
          if (decl.kind === "float") {
            return `{ let __v = self.${field}.get(${scope.getArg}).copied().unwrap_or(${formatFloat(decl.initial)}); if __v.is_finite() { __v.to_string() } else { "null".to_string() } }`;
          }
          return `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap, keySlotMap)})`;
        }
        if (decl.kind === "bool" || decl.kind === "int") {
          return `self.${field}`;
        }
        if (decl.kind === "float" || decl.kind === "pane_grid") {
          return `if self.${field}.is_finite() { self.${field}.to_string() } else { "null".to_string() }`;
        }
        return `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap, keySlotMap)})`;
      }
    }
  }

  private emitEffectArgAsString(
    arg: EffectArgExpr,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
    keySlotMap: ReadonlyMap<string, string> = new Map(),
  ): string {
    switch (arg.kind) {
      case "string":
        return `${escapeRustString(arg.value)}.to_string()`;
      case "number":
        return `${escapeRustString(String(arg.value))}.to_string()`;
      case "boolean":
        return `${escapeRustString(String(arg.value))}.to_string()`;
      case "state": {
        const field = assertIdent(arg.field, "state field");
        const decl = this.getDecl(field);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          arg.index_var,
          arg.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          switch (decl.kind) {
            case "string":
              return `self.${field}.get(${scope.getArg}).cloned().unwrap_or_else(|| ${escapeRustString(decl.initial)}.to_string())`;
            case "string_list":
              return `self.${field}.get(${scope.getArg}).map(|v| v.join(",")).unwrap_or_else(|| ${escapeRustString(decl.initial.join(","))}.to_string())`;
            case "bool":
              return `self.${field}.get(${scope.getArg}).copied().unwrap_or(${decl.initial}).to_string()`;
            case "int":
              return `self.${field}.get(${scope.getArg}).copied().unwrap_or(${Math.round(decl.initial)}i32).to_string()`;
            case "float":
              return `self.${field}.get(${scope.getArg}).copied().unwrap_or(${formatFloat(decl.initial)}).to_string()`;
            case "struct":
              return `format!("{:?}", self.${field}.get(${scope.getArg}).cloned().unwrap_or_else(__draki_default_${field}))`;
            case "struct_list":
              return `format!("{:?}", self.${field}.get(${scope.getArg}).cloned().unwrap_or_else(__draki_default_${field}))`;
          }
        }
        switch (decl.kind) {
          case "string":
          case "markdown_items":
          case "qr_data":
          case "text_editor":
            return `self.${field}.clone()`;
          case "string_list":
          case "combo_box":
            return `self.${field}.join(",")`;
          case "bool":
          case "int":
          case "float":
          case "pane_grid":
            return `self.${field}.to_string()`;
          case "struct":
          case "struct_list":
            return `format!("{:?}", self.${field})`;
          default: {
            const _exhaustive: never = decl;
            throw new StaticEvalError(`Unsupported state kind: ${String(_exhaustive)}`);
          }
        }
      }
      case "param": {
        const name = assertIdent(arg.name, "route param");
        this.updateParamSet.add(name);
        return `param_${name}.to_string()`;
      }
      case "route_pathname":
        this.updateNeedsPathname = true;
        return `route_pathname.to_string()`;
    }
  }

  private emitEffectArgAsStrRef(
    arg: EffectArgExpr,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
    keySlotMap: ReadonlyMap<string, string> = new Map(),
  ): string {
    if (arg.kind === "state") {
      const field = assertIdent(arg.field, "state field");
      const decl = this.getDecl(field);
      const scope = this.resolveScopeAccess(
        field,
        decl,
        arg.index_var,
        arg.key_expr,
        idxSlotMap,
        keySlotMap,
      );
      if (scope.mode !== "none" && decl.kind === "string") {
        return `self.${field}.get(${scope.getArg}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)})`;
      }
    }
    const raw = this.emitEffectArgAsString(arg, idxSlotMap, keySlotMap);
    if (raw.startsWith('"') && raw.endsWith(".to_string()")) {
      return raw.slice(0, -".to_string()".length);
    }
    if (raw === "route_pathname.to_string()") {
      return "route_pathname";
    }
    if (/^param_[A-Za-z0-9_]+\.to_string\(\)$/.test(raw)) {
      return raw.slice(0, -".to_string()".length);
    }
    if (raw.endsWith(".clone()")) {
      return `&${raw.slice(0, -".clone()".length)}`;
    }
    return `&${raw}`;
  }

  private emitI18nJsonValueExpr(
    arg: EffectArgExpr,
    hint: I18nArgHint | undefined,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
    keySlotMap: ReadonlyMap<string, string> = new Map(),
  ): { expr: string; nativeTypeMatchesHint: boolean } {
    const emitStateBool = (field: string, indexVar?: string, keyExpr?: IrExpr): string => {
      const decl = this.getDecl(field);
      const scope = this.resolveScopeAccess(field, decl, indexVar, keyExpr, idxSlotMap, keySlotMap);
      if (scope.mode !== "none" && decl.kind === "bool") {
        return `self.${field}.get(${scope.getArg}).copied().unwrap_or(${decl.initial})`;
      }
      return `self.${field}`;
    };
    const emitStateInt = (field: string, indexVar?: string, keyExpr?: IrExpr): string => {
      const decl = this.getDecl(field);
      const scope = this.resolveScopeAccess(field, decl, indexVar, keyExpr, idxSlotMap, keySlotMap);
      if (scope.mode !== "none" && decl.kind === "int") {
        return `self.${field}.get(${scope.getArg}).copied().unwrap_or(${Math.round(decl.initial)}i32)`;
      }
      return `self.${field}`;
    };
    const emitStateFloat = (field: string, indexVar?: string, keyExpr?: IrExpr): string => {
      const decl = this.getDecl(field);
      const scope = this.resolveScopeAccess(field, decl, indexVar, keyExpr, idxSlotMap, keySlotMap);
      if (scope.mode !== "none" && decl.kind === "float") {
        return `{ let __v = self.${field}.get(${scope.getArg}).copied().unwrap_or(${formatFloat(decl.initial)}); if __v.is_finite() { __v.to_string() } else { super::__draki_json_string(&__v.to_string()) } }`;
      }
      return `if self.${field}.is_finite() { self.${field}.to_string() } else { super::__draki_json_string(&self.${field}.to_string()) }`;
    };

    if (hint === "str") {
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap, keySlotMap)})`,
        nativeTypeMatchesHint: true,
      };
    }
    if (hint === "bool") {
      if (arg.kind === "boolean") {
        return { expr: String(arg.value), nativeTypeMatchesHint: true };
      }
      if (arg.kind === "state") {
        const field = assertIdent(arg.field, "state field");
        if (this.getDecl(field).kind === "bool") {
          return {
            expr: emitStateBool(field, arg.index_var, arg.key_expr),
            nativeTypeMatchesHint: true,
          };
        }
      }
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap, keySlotMap)})`,
        nativeTypeMatchesHint: false,
      };
    }
    if (hint === "num" || hint === "int" || hint === "float") {
      if (arg.kind === "number") {
        return { expr: emitJsonNumberLiteralExpr(arg.value), nativeTypeMatchesHint: true };
      }
      if (arg.kind === "state") {
        const field = assertIdent(arg.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind === "int") {
          return {
            expr: emitStateInt(field, arg.index_var, arg.key_expr),
            nativeTypeMatchesHint: true,
          };
        }
        if (decl.kind === "float") {
          return {
            expr: emitStateFloat(field, arg.index_var, arg.key_expr),
            nativeTypeMatchesHint: true,
          };
        }
      }
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap, keySlotMap)})`,
        nativeTypeMatchesHint: false,
      };
    }
    if (arg.kind === "boolean") {
      return { expr: String(arg.value), nativeTypeMatchesHint: true };
    }
    if (arg.kind === "number") {
      return { expr: emitJsonNumberLiteralExpr(arg.value), nativeTypeMatchesHint: true };
    }
    if (arg.kind === "state") {
      const field = assertIdent(arg.field, "state field");
      const decl = this.getDecl(field);
      if (decl.kind === "bool") {
        return {
          expr: emitStateBool(field, arg.index_var, arg.key_expr),
          nativeTypeMatchesHint: true,
        };
      }
      if (decl.kind === "int") {
        return {
          expr: emitStateInt(field, arg.index_var, arg.key_expr),
          nativeTypeMatchesHint: true,
        };
      }
      if (decl.kind === "float") {
        return {
          expr: emitStateFloat(field, arg.index_var, arg.key_expr),
          nativeTypeMatchesHint: true,
        };
      }
    }
    return {
      expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap, keySlotMap)})`,
      nativeTypeMatchesHint: true,
    };
  }

  private emitI18nPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
    keySlotMap: ReadonlyMap<string, string> = new Map(),
  ): string | null {
    const strRef = (a: EffectArgExpr) => this.emitEffectArgAsStrRef(a, idxSlotMap, keySlotMap);
    if (op.command === "set_locale" && op.args.length >= 1) {
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}))`;
    }
    if (op.command === "clear_overrides") {
      if (op.args.length === 0) return '"{}".to_string()';
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}))`;
    }
    if (op.command === "load_json" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"json\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}))`;
    }
    if (op.command === "load_file" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"path\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}))`;
    }
    if (op.command === "set_override" && op.args.length >= 3) {
      return `format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}), super::__draki_json_string(${strRef(op.args[2]!)}))`;
    }
    if (op.command === "remove_override" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"key\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}))`;
    }
    if (op.command === "resolve" && op.args.length >= 1 && (op.args.length - 1) % 2 === 0) {
      const keyExpr = `super::__draki_json_string(${strRef(op.args[0]!)})`;
      if (op.args.length === 1) {
        return `format!("{{\\"key\\":{}}}", ${keyExpr})`;
      }
      const pairs: Array<{
        keyArg: EffectArgExpr;
        valArg: EffectArgExpr;
        parsedKey?: { name: string; hint?: I18nArgHint };
        val: { expr: string; nativeTypeMatchesHint: boolean };
      }> = [];
      const seenKeys = new Set<string>();
      let useObject = true;
      for (let i = 1; i < op.args.length; i += 2) {
        const keyArg = op.args[i]!;
        const valArg = op.args[i + 1]!;
        if (keyArg.kind === "string") {
          const parsedKey = parseI18nTypedKey(keyArg.value);
          const hasAmbiguousStrippedSuffix =
            parsedKey.hint !== undefined && parseI18nTypedKey(parsedKey.name).hint !== undefined;
          const val = this.emitI18nJsonValueExpr(valArg, parsedKey.hint, idxSlotMap, keySlotMap);
          if (
            hasAmbiguousStrippedSuffix ||
            !val.nativeTypeMatchesHint ||
            seenKeys.has(parsedKey.name)
          ) {
            useObject = false;
          }
          seenKeys.add(parsedKey.name);
          pairs.push({ keyArg, valArg, parsedKey, val });
        } else {
          useObject = false;
          const val = this.emitI18nJsonValueExpr(valArg, undefined, idxSlotMap, keySlotMap);
          pairs.push({ keyArg, valArg, val });
        }
      }

      const fmtArgs: string[] = [keyExpr];
      if (useObject) {
        const entries: string[] = [];
        for (const pair of pairs) {
          entries.push(`${escapeRustFormatBraces(JSON.stringify(pair.parsedKey!.name))}:{}`);
          fmtArgs.push(pair.val.expr);
        }
        const fmt = `{{"key":{},"args":{{${entries.join(",")}}}}}`;
        return `format!(${escapeRustString(fmt)}, ${fmtArgs.join(", ")})`;
      }

      const entries: string[] = [];
      for (const pair of pairs) {
        entries.push("[{},{}]");
        fmtArgs.push(`super::__draki_json_string(${strRef(pair.keyArg)})`);
        fmtArgs.push(pair.val.expr);
      }
      const fmt = `{{"key":{},"args":[${entries.join(",")}]}}`;
      return `format!(${escapeRustString(fmt)}, ${fmtArgs.join(", ")})`;
    }
    return null;
  }

  private emitMultiWindowPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
    keySlotMap: ReadonlyMap<string, string> = new Map(),
  ): string | null {
    const strRef = (a: EffectArgExpr) => this.emitEffectArgAsStrRef(a, idxSlotMap, keySlotMap);
    const jsonExpr = (a: EffectArgExpr) => this.emitEffectArgExpr(a, idxSlotMap, keySlotMap);
    if (op.command === "open" && op.args.length >= 9) {
      return `format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}), super::__draki_json_string(${strRef(op.args[2]!)}), ${jsonExpr(op.args[3]!)}, ${jsonExpr(op.args[4]!)}, ${jsonExpr(op.args[5]!)}, ${jsonExpr(op.args[6]!)}, ${jsonExpr(op.args[7]!)}, ${jsonExpr(op.args[8]!)})`;
    }
    if ((op.command === "close" || op.command === "focus") && op.args.length >= 1) {
      return `format!("{{\\"label\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}))`;
    }
    if (op.command === "navigate" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"route\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}))`;
    }
    if (op.command === "set_title" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"title\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}))`;
    }
    if (op.command === "set_size" && op.args.length >= 3) {
      return `format!("{{\\"label\\":{},\\"width\\":{},\\"height\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), ${jsonExpr(op.args[1]!)}, ${jsonExpr(op.args[2]!)})`;
    }
    if (op.command === "set_position" && op.args.length >= 3) {
      return `format!("{{\\"label\\":{},\\"x\\":{},\\"y\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), ${jsonExpr(op.args[1]!)}, ${jsonExpr(op.args[2]!)})`;
    }
    if (op.command === "set_visible" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), ${jsonExpr(op.args[1]!)})`;
    }
    if (op.command === "set_always_on_top" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), ${jsonExpr(op.args[1]!)})`;
    }
    if (op.command === "broadcast" && op.args.length >= 3) {
      return `format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}), super::__draki_json_string(${strRef(op.args[2]!)}))`;
    }
    if (op.command === "send_message" && op.args.length >= 4) {
      return `format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${strRef(op.args[0]!)}), super::__draki_json_string(${strRef(op.args[1]!)}), super::__draki_json_string(${strRef(op.args[2]!)}), super::__draki_json_string(${strRef(op.args[3]!)}))`;
    }
    return null;
  }

  private emitPluginPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
    keySlotMap: ReadonlyMap<string, string> = new Map(),
  ): string {
    if (op.plugin === "i18n") {
      const i18nExpr = this.emitI18nPayloadExpr(op, idxSlotMap, keySlotMap);
      if (i18nExpr !== null) return i18nExpr;
    }
    if (op.plugin === "multi-window") {
      const mwExpr = this.emitMultiWindowPayloadExpr(op, idxSlotMap, keySlotMap);
      if (mwExpr !== null) return mwExpr;
    }
    if (op.plugin === "notification" && op.command === "send") {
      if (op.args.length === 0) return '"{}".to_string()';
      if (op.args.length === 1) {
        return `format!("{{\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap, keySlotMap)}))`;
      }
      return `format!("{{\\"title\\":{},\\"body\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap, keySlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap, keySlotMap)}))`;
    }
    if (op.plugin === "dialog" && op.args.length === 0) {
      return '"{}".to_string()';
    }
    if (op.args.length === 0) return "String::new()";
    if (op.args.length === 1) return this.emitEffectArgAsString(op.args[0]!, idxSlotMap, keySlotMap);
    return `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((a) => this.emitEffectArgAsString(a, idxSlotMap, keySlotMap)).join(", ")})`;
  }

  private ensureClipboardReadVariant(targetField: string): string {
    const fieldIdent = assertIdent(targetField, "state field");
    const existing = this.clipReadVariantByField.get(fieldIdent);
    if (existing) return existing;

    this.getDecl(fieldIdent);
    const variantName = this.allocateVariantName(`Clipboard_${fieldIdent}`);
    this.variants.push({
      variantName,
      payloadType: "Option<String>",
      bodyLines: ["if let Some(text) = v {", `    self.${fieldIdent} = text;`, "}"],
      effectExprs: [],
    });
    this.clipReadVariantByField.set(fieldIdent, variantName);
    return variantName;
  }

  private ensurePluginResultVariant(targetField: string): string {
    const fieldIdent = assertIdent(targetField, "state field");
    const existing = this.pluginResultVariantByField.get(fieldIdent);
    if (existing) return existing;

    this.getDecl(fieldIdent);
    const variantName = this.allocateVariantName(`Plugin_result_${fieldIdent}`);
    this.variants.push({
      variantName,
      payloadType: "Option<String>",
      bodyLines: ["if let Some(value) = v {", `    self.${fieldIdent} = value;`, "}"],
      effectExprs: [],
    });
    this.pluginResultVariantByField.set(fieldIdent, variantName);
    return variantName;
  }

  private emitSingleOp(
    op: LocalStateOp,
    idxSlotMap: ReadonlyMap<string, string>,
    keySlotMap: ReadonlyMap<string, string>,
    takeValParam: () => string,
  ): { bodyLines: string[]; effectExpr?: string } {
    switch (op.op) {
      case "set_bool": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return { bodyLines: [`self.${field}.insert(${scope.insertArg}, ${op.value});`] };
        }
        return { bodyLines: [`self.${field} = ${op.value};`] };
      }
      case "toggle": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none" && decl.kind === "bool") {
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${scope.entryArg}).or_insert(${decl.initial});`,
              `*__entry = !*__entry;`,
            ],
          };
        }
        return { bodyLines: [`self.${field} = !self.${field};`] };
      }
      case "set_number": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}i32`;
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return { bodyLines: [`self.${field}.insert(${scope.insertArg}, ${lit});`] };
        }
        return {
          bodyLines: [
            `self.${field} = ${decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}`};`,
          ],
        };
      }
      case "inc": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none" && (decl.kind === "int" || decl.kind === "float")) {
          const initLit =
            decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}i32`;
          return {
            bodyLines: [`*self.${field}.entry(${scope.entryArg}).or_insert(${initLit}) += ${lit};`],
          };
        }
        return { bodyLines: [`self.${field} += ${lit};`] };
      }
      case "dec": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none" && (decl.kind === "int" || decl.kind === "float")) {
          const initLit =
            decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}i32`;
          return {
            bodyLines: [`*self.${field}.entry(${scope.entryArg}).or_insert(${initLit}) -= ${lit};`],
          };
        }
        return { bodyLines: [`self.${field} -= ${lit};`] };
      }
      case "set_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return {
            bodyLines: [
              `self.${field}.insert(${scope.insertArg}, ${escapeRustString(op.value)}.to_string());`,
            ],
          };
        }
        return { bodyLines: [`self.${field} = ${escapeRustString(op.value)}.to_string();`] };
      }
      case "clear_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return { bodyLines: [`self.${field}.insert(${scope.insertArg}, String::new());`] };
        }
        return { bodyLines: [`self.${field}.clear();`] };
      }
      case "cycle_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (op.options.length === 0) {
          throw new StaticEvalError(`cycle_string on "${field}" requires at least one option.`);
        }
        const list = op.options.map(escapeRustString).join(", ");
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none" && decl.kind === "string") {
          return {
            bodyLines: [
              `let options: &[&str] = &[${list}];`,
              `let current = self.${field}.get(${scope.getArg}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)});`,
              `let next_idx = options.iter().position(|&s| s == current).map_or(0, |i| (i + 1) % options.len());`,
              `self.${field}.insert(${scope.insertArg}, options[next_idx].to_string());`,
            ],
          };
        }
        return {
          bodyLines: [
            `let options: &[&str] = &[${list}];`,
            `let next_idx = options.iter().position(|&s| s == self.${field}.as_str()).map_or(0, |i| (i + 1) % options.len());`,
            `self.${field} = options[next_idx].to_string();`,
          ],
        };
      }
      case "set_expr": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const valParam = takeValParam();
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return { bodyLines: [`self.${field}.insert(${scope.insertArg}, ${valParam});`] };
        }
        return { bodyLines: [`self.${field} = ${valParam};`] };
      }
      case "set_struct_field": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct") {
          throw new StaticEvalError(`set_struct_field requires struct state field "${field}".`);
        }
        const accessPath = resolveStructAccessPath(op.struct_field, op.field_path, decl.fields);
        const valParam = takeValParam();
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return {
            bodyLines: [
              `self.${field}.entry(${scope.entryArg}).or_insert_with(__draki_default_${field}).${accessPath} = ${valParam};`,
            ],
          };
        }
        return { bodyLines: [`self.${field}.${accessPath} = ${valParam};`] };
      }
      case "set_struct": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct") {
          throw new StaticEvalError(`set_struct requires struct state field "${field}".`);
        }
        const valParam = takeValParam();
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return { bodyLines: [`self.${field}.insert(${scope.insertArg}, ${valParam});`] };
        }
        return { bodyLines: [`self.${field} = ${valParam};`] };
      }
      case "toggle_struct_field": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct") {
          throw new StaticEvalError(`toggle_struct_field requires struct state field "${field}".`);
        }
        const accessPath = resolveStructAccessPath(op.struct_field, op.field_path, decl.fields);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${scope.entryArg}).or_insert_with(__draki_default_${field});`,
              `__entry.${accessPath} = !__entry.${accessPath};`,
            ],
          };
        }
        return { bodyLines: [`self.${field}.${accessPath} = !self.${field}.${accessPath};`] };
      }
      case "reset_struct": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct") {
          throw new StaticEvalError(`reset_struct requires struct state field "${field}".`);
        }
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return { bodyLines: [`self.${field}.remove(${scope.removeArg});`] };
        }
        return { bodyLines: [`self.${field} = __draki_default_${field}();`] };
      }
      case "push_struct": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(`push_struct requires struct_list state field "${field}".`);
        }
        const structIdent = assertIdent(decl.struct_name, "struct");
        const fieldInits = decl.fields.map((f) => {
          const fIdent = assertIdent(f.rust_name, "struct field");
          return `${fIdent}: ${takeValParam()}`;
        });
        const itemLit = `${structIdent} { ${fieldInits.join(", ")} }`;
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return {
            bodyLines: [
              `self.${field}.entry(${scope.entryArg}).or_insert_with(__draki_default_${field}).push(${itemLit});`,
            ],
          };
        }
        return { bodyLines: [`self.${field}.push(${itemLit});`] };
      }
      case "update_struct_at": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(`update_struct_at requires struct_list state field "${field}".`);
        }
        const targetIdx = takeValParam();
        const assignLines: string[] = [];
        for (const f of decl.fields) {
          if (!structFieldProvided(op.fields, f)) continue;
          const fIdent = assertIdent(f.rust_name, "struct field");
          assignLines.push(`    __item.${fIdent} = ${takeValParam()};`);
        }
        if (op.nested_fields) {
          for (const nf of op.nested_fields) {
            const accessPath = resolveStructAccessPath(nf.struct_field, nf.field_path, decl.fields);
            assignLines.push(`    __item.${accessPath} = ${takeValParam()};`);
          }
        }
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return {
            bodyLines: [
              `let __list = self.${field}.entry(${scope.entryArg}).or_insert_with(__draki_default_${field});`,
              `if let Some(__item) = __list.get_mut(${targetIdx}) {`,
              ...assignLines,
              "}",
            ],
          };
        }
        return {
          bodyLines: [
            `if let Some(__item) = self.${field}.get_mut(${targetIdx}) {`,
            ...assignLines,
            "}",
          ],
        };
      }
      case "toggle_struct_at": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(`toggle_struct_at requires struct_list state field "${field}".`);
        }
        const accessPath = resolveStructAccessPath(op.struct_field, op.field_path, decl.fields);
        const targetIdx = takeValParam();
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return {
            bodyLines: [
              `let __list = self.${field}.entry(${scope.entryArg}).or_insert_with(__draki_default_${field});`,
              `if let Some(__item) = __list.get_mut(${targetIdx}) {`,
              `    __item.${accessPath} = !__item.${accessPath};`,
              "}",
            ],
          };
        }
        return {
          bodyLines: [
            `if let Some(__item) = self.${field}.get_mut(${targetIdx}) {`,
            `    __item.${accessPath} = !__item.${accessPath};`,
            "}",
          ],
        };
      }
      case "reset_struct_list": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `reset_struct_list requires struct_list state field "${field}".`,
          );
        }
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return { bodyLines: [`self.${field}.remove(${scope.removeArg});`] };
        }
        return { bodyLines: [`self.${field} = __draki_default_${field}();`] };
      }
      case "push_literal": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none" && decl.kind === "string_list") {
          const initOp = emitStringListOrInsertWith(decl.initial);
          return {
            bodyLines: [
              `self.${field}.entry(${scope.entryArg}).${initOp}.push(${escapeRustString(op.value)}.to_string());`,
            ],
          };
        }
        return {
          bodyLines: [`self.${field}.push(${escapeRustString(op.value)}.to_string());`],
        };
      }
      case "push_from": {
        const field = assertIdent(op.field, "state field");
        const sourceField = assertIdent(op.source_field, "state field");
        const targetDecl = this.getDecl(field);
        const sourceDecl = this.getDecl(sourceField);
        const targetScope = this.resolveScopeAccess(
          field,
          targetDecl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        const sourceScope = this.resolveScopeAccess(
          sourceField,
          sourceDecl,
          op.source_index_var,
          op.source_key_expr,
          idxSlotMap,
          keySlotMap,
        );
        const pushStmt = (valExpr: string) =>
          targetScope.mode !== "none" && targetDecl.kind === "string_list"
            ? `self.${field}.entry(${targetScope.entryArg}).${emitStringListOrInsertWith(targetDecl.initial)}.push(${valExpr});`
            : `self.${field}.push(${valExpr});`;

        const lines: string[] = [];
        const srcExpr =
          sourceScope.mode !== "none" && sourceDecl.kind === "string"
            ? `self.${sourceField}.get(${sourceScope.getArg}).map(|s| s.as_str()).unwrap_or(${escapeRustString(sourceDecl.initial)})`
            : `self.${sourceField}.as_str()`;

        if (op.trim) {
          lines.push(`let trimmed = (${srcExpr}).trim();`);
          if (op.skip_empty) {
            lines.push("if !trimmed.is_empty() {");
            lines.push("    let __owned = trimmed.to_string();");
            lines.push(`    ${pushStmt("__owned")}`);
            lines.push("}");
          } else {
            lines.push("let __owned = trimmed.to_string();");
            lines.push(pushStmt("__owned"));
          }
        } else {
          lines.push(`let __owned = (${srcExpr}).to_string();`);
          lines.push(pushStmt("__owned"));
        }
        return { bodyLines: lines };
      }
      case "clear_list": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none") {
          return { bodyLines: [`self.${field}.insert(${scope.insertArg}, Vec::new());`] };
        }
        return { bodyLines: [`self.${field}.clear();`] };
      }
      case "remove_at": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        let removeIdxExpr: string;
        if (op.index_literal !== undefined) {
          removeIdxExpr = String(Math.max(0, Math.trunc(op.index_literal)));
        } else if (op.index_var !== undefined) {
          const slot = idxSlotMap.get(op.index_var);
          if (!slot) {
            throw new StaticEvalError(
              `Indexed removeAt(idx) on "${field}" is missing loop index parameter.`,
            );
          }
          removeIdxExpr = slot;
        } else if (op.index_expr !== undefined) {
          removeIdxExpr = takeValParam();
        } else {
          throw new StaticEvalError(
            `remove_at on "${field}" requires index_literal, index_var, or index_expr.`,
          );
        }
        const scope = this.resolveScopeAccess(
          field,
          decl,
          op.scope_index_var,
          op.key_expr,
          idxSlotMap,
          keySlotMap,
        );
        if (scope.mode !== "none" && (decl.kind === "string_list" || decl.kind === "struct_list")) {
          const initOp =
            decl.kind === "struct_list"
              ? `or_insert_with(__draki_default_${field})`
              : emitStringListOrInsertWith(decl.initial);
          return {
            bodyLines: [
              `let __list = self.${field}.entry(${scope.entryArg}).${initOp};`,
              `if ${removeIdxExpr} < __list.len() {`,
              `    __list.remove(${removeIdxExpr});`,
              "}",
            ],
          };
        }
        return {
          bodyLines: [
            `if ${removeIdxExpr} < self.${field}.len() {`,
            `    self.${field}.remove(${removeIdxExpr});`,
            "}",
          ],
        };
      }
      case "clipboard_write": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `draki_web_core::WebEffect::ClipboardWrite(${this.emitEffectArgAsString(op.value, idxSlotMap, keySlotMap)})`,
        };
      }
      case "clipboard_read": {
        this.hasAsyncOps = true;
        const variant = this.ensureClipboardReadVariant(op.target_field);
        return {
          bodyLines: [],
          effectExpr: `draki_web_core::WebEffect::ClipboardRead(Box::new(${this.messageType}::${variant}))`,
        };
      }
      case "widget_focus": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `draki_web_core::WebEffect::Focus(${escapeRustString(op.target_id)}.to_string())`,
        };
      }
      case "widget_focus_next": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: "draki_web_core::WebEffect::FocusNext",
        };
      }
      case "widget_focus_previous": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: "draki_web_core::WebEffect::FocusPrevious",
        };
      }
      case "widget_snap_to_end": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `draki_web_core::WebEffect::SnapToEnd(${escapeRustString(op.target_id)}.to_string())`,
        };
      }
      case "plugin_effect": {
        this.hasAsyncOps = true;
        const payloadExpr = this.emitPluginPayloadExpr(op, idxSlotMap, keySlotMap);
        const onResultExpr = op.target_field
          ? `Some(Box::new(${this.messageType}::${this.ensurePluginResultVariant(op.target_field)}))`
          : "None";
        return {
          bodyLines: [],
          effectExpr: `draki_web_core::WebEffect::PluginEffect { event: draki_web_core::draki_runtime::PluginEvent::new(${escapeRustString(op.plugin)}, ${escapeRustString(op.command)}, ${payloadExpr}), on_result: ${onResultExpr} }`,
        };
      }
    }
  }

  public registerAction(ops: readonly LocalStateOp[], specs?: DynamicActionSpecs): string {
    const indexVars = specs?.indexVars ?? collectLocalOpsIndexVars(ops);
    const keyExprs = specs?.keyExprs ?? collectLocalOpsKeyExprs(ops);
    const valueTypes = specs?.valueTypes ?? specs?.setExprTypes ?? [];
    const idxSlotMap = new Map<string, string>();
    const keySlotMap = new Map<string, string>();
    const payloadParams: EmittedMsgPayloadParam[] = [];
    for (let i = 0; i < indexVars.length; i++) {
      const slot = `__idx_${i}`;
      idxSlotMap.set(indexVars[i]!, slot);
      payloadParams.push({ name: slot, type: "usize" });
    }
    for (let k = 0; k < keyExprs.length; k++) {
      const slot = `__key_${k}`;
      keySlotMap.set(keyExprCanonicalKey(keyExprs[k]!), slot);
      payloadParams.push({ name: slot, type: "String" });
    }
    for (let j = 0; j < valueTypes.length; j++) {
      payloadParams.push({ name: `__val_${j}`, type: valueTypes[j]! });
    }

    const key = `action:${JSON.stringify(canonicalizeOpsForKey(ops, idxSlotMap, keySlotMap, valueTypes, this.declMap))}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const variantName = this.allocateVariantName(
      preferredActionVariantName(ops, this.variants.length),
    );
    const bodyLines: string[] = [];
    const effectExprs: string[] = [];
    let valCursor = 0;
    const takeValParam = (): string => {
      if (valCursor >= valueTypes.length) {
        throw new StaticEvalError(`Action "${variantName}" is missing a dynamic payload parameter.`);
      }
      return `__val_${valCursor++}`;
    };
    for (const op of ops) {
      const emitted = this.emitSingleOp(op, idxSlotMap, keySlotMap, takeValParam);
      bodyLines.push(...emitted.bodyLines);
      if (emitted.effectExpr) effectExprs.push(emitted.effectExpr);
    }
    this.variants.push({
      variantName,
      ...(payloadParams.length > 0 ? { payloadParams } : {}),
      bodyLines,
      effectExprs,
    });
    this.dedupKeyToVariant.set(key, variantName);
    return variantName;
  }

  public registerSetter(
    field: string,
    formatTemplate?: string,
    scopeMode?: "index" | "key" | boolean,
  ): string {
    const fieldIdent = assertIdent(field, "state field");
    const decl = this.getDecl(fieldIdent);
    const mode: "none" | "index" | "key" =
      scopeMode === "key" || isKeyScopedDecl(decl)
        ? "key"
        : scopeMode === "index" || scopeMode === true || isIndexScopedDecl(decl)
          ? "index"
          : "none";
    const hasTemplate = formatTemplate !== undefined;
    const scopeTag = mode === "key" ? ":scoped_key" : mode === "index" ? ":scoped" : "";
    const key = hasTemplate
      ? `setter:${fieldIdent}${scopeTag}:fmt:${formatTemplate}`
      : `setter:${fieldIdent}${scopeTag}:raw`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    let payloadType: string;
    let bodyLines: string[];

    const assign = (rhs: string) =>
      mode === "key"
        ? `self.${fieldIdent}.insert(__key, ${rhs});`
        : mode === "index"
          ? `self.${fieldIdent}.insert(__idx, ${rhs});`
          : `self.${fieldIdent} = ${rhs};`;

    if (decl.kind === "bool") {
      payloadType = "bool";
      bodyLines = [assign("v")];
    } else if (decl.kind === "float") {
      payloadType = "f32";
      bodyLines = [assign("v")];
    } else if (decl.kind === "int") {
      payloadType = "i32";
      bodyLines = [assign("v")];
    } else if (decl.kind === "string") {
      payloadType = "String";
      if (hasTemplate) {
        bodyLines = formatTemplate.includes("{}")
          ? [assign(`format!(${escapeRustString(formatSetterTemplate(formatTemplate))})`)]
          : ["let _ = v;", assign(`${escapeRustString(formatTemplate)}.to_string()`)];
      } else {
        bodyLines = [assign("v")];
      }
    } else if (decl.kind === "text_editor") {
      payloadType = "String";
      bodyLines = [`self.${fieldIdent} = v;`];
    } else {
      throw new StaticEvalError(
        `State field "${fieldIdent}" (${decl.kind}) cannot be used directly as a payload setter.`,
      );
    }

    const variantName = this.allocateVariantName(
      hasTemplate ? `Format_${fieldIdent}` : `Set_${fieldIdent}`,
    );
    this.variants.push({
      variantName,
      ...(mode === "key"
        ? {
            payloadParams: [
              { name: "__key", type: "String" },
              { name: "v", type: payloadType },
            ],
          }
        : mode === "index"
          ? {
              payloadParams: [
                { name: "__idx", type: "usize" },
                { name: "v", type: payloadType },
              ],
            }
          : { payloadType }),
      bodyLines,
      effectExprs: [],
    });
    this.dedupKeyToVariant.set(key, variantName);
    return variantName;
  }

  public registerWidgetAction(
    field: string,
    widgetKind: LocalWidgetActionBinding["widgetKind"],
    syncMarkdownField?: string,
    dirtyField?: string,
  ): string {
    const fieldIdent = assertIdent(field, "state field");
    const syncMdIdent = syncMarkdownField
      ? assertIdent(syncMarkdownField, "state field")
      : undefined;
    const dirtyIdent = dirtyField ? assertIdent(dirtyField, "state field") : undefined;
    const key = `widget:${widgetKind}:${fieldIdent}:${syncMdIdent ?? ""}:${dirtyIdent ?? ""}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    if (widgetKind === "pane_grid_resize") {
      const variantName = this.allocateVariantName(`Resize_${fieldIdent}`);
      this.variants.push({
        variantName,
        payloadType: "f32",
        bodyLines: [`self.${fieldIdent} = v.clamp(0.1, 0.9);`],
        effectExprs: [],
      });
      this.dedupKeyToVariant.set(key, variantName);
      return variantName;
    }

    if (widgetKind === "pane_grid_drag") {
      const variantName = this.allocateVariantName(`Drag_${fieldIdent}`);
      this.variants.push({
        variantName,
        payloadType: "()",
        bodyLines: ["let _ = v;"],
        effectExprs: [],
      });
      this.dedupKeyToVariant.set(key, variantName);
      return variantName;
    }

    const variantName = this.allocateVariantName(`Edit_${fieldIdent}`);
    const bodyLines = [
      `self.${fieldIdent} = v;`,
      ...(syncMdIdent ? [`self.${syncMdIdent} = self.${fieldIdent}.clone();`] : []),
      ...(dirtyIdent ? [`self.${dirtyIdent} = true;`] : []),
    ];
    this.variants.push({
      variantName,
      payloadType: "String",
      bodyLines,
      effectExprs: [],
    });
    this.dedupKeyToVariant.set(key, variantName);
    return variantName;
  }

  public registerIndexedRemove(field: string): string {
    const fieldIdent = assertIdent(field, "state field");
    const key = `remove_at_idx:${fieldIdent}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    this.getDecl(fieldIdent);
    const variantName = this.allocateVariantName(`Remove_${fieldIdent}`);
    this.variants.push({
      variantName,
      payloadType: "usize",
      bodyLines: [`if v < self.${fieldIdent}.len() {`, `    self.${fieldIdent}.remove(v);`, "}"],
      effectExprs: [],
    });
    this.dedupKeyToVariant.set(key, variantName);
    return variantName;
  }
}

export interface EmittedAutoStateModule {
  code: string;
  hasMsg: boolean;
  updateParams: string[];
  updateNeedsPathname: boolean;
}

export function emitWebEffectRuntime(): string[] {
  return [
    "#[allow(dead_code)]",
    "trait IntoWebEffect<M: 'static> {",
    "    fn into_web_effect(self, wrap: fn(M) -> AppMessage) -> draki_web_core::WebEffect<AppMessage>;",
    "}",
    "",
    "impl<M: 'static> IntoWebEffect<M> for () {",
    "    fn into_web_effect(self, _wrap: fn(M) -> AppMessage) -> draki_web_core::WebEffect<AppMessage> {",
    "        draki_web_core::WebEffect::None",
    "    }",
    "}",
    "",
    "impl<M: 'static> IntoWebEffect<M> for draki_web_core::WebEffect<M> {",
    "    fn into_web_effect(self, wrap: fn(M) -> AppMessage) -> draki_web_core::WebEffect<AppMessage> {",
    "        self.map(wrap)",
    "    }",
    "}",
  ];
}

export function emitAutoStateModule(
  moduleName: string,
  stateType: string,
  messageType: string,
  collector: AutoMessageCollector,
): EmittedAutoStateModule {
  const modIdent = assertIdent(moduleName, "state module");
  const stateIdent = assertIdent(stateType, "state struct");
  const messageIdent = assertIdent(messageType, "state message");
  const structDefLines: string[] = [];
  const emittedStructNames = new Set<string>();
  const fields: string[] = [];
  const defaults: string[] = [];

  for (const decl of collector.decls) {
    const field = assertIdent(decl.id, "state field");
    if (decl.kind === "struct" || decl.kind === "struct_list") {
      const structIdent = assertIdent(decl.struct_name, "struct");
      emitStructDefsRecursive(
        structIdent,
        decl.fields,
        emittedStructNames,
        structDefLines,
        decl.kind === "struct" ? decl.initial : undefined,
      );
      if (decl.kind === "struct") {
        structDefLines.push(
          `    pub fn __draki_default_${field}() -> ${structIdent} {`,
          `        ${emitStructLiteral(structIdent, decl.fields, decl.initial)}`,
          "    }",
          "",
        );
      } else {
        const bodyExpr =
          decl.initial.length === 0
            ? "Vec::new()"
            : `vec![${decl.initial.map((row) => emitStructLiteral(structIdent, decl.fields, row)).join(", ")}]`;
        structDefLines.push(
          `    pub fn __draki_default_${field}() -> Vec<${structIdent}> {`,
          `        ${bodyExpr}`,
          "    }",
          "",
        );
      }
    }

    if (isScopedDecl(decl)) {
      const mapKeyType = isKeyScopedDecl(decl) ? "String" : "usize";
      let mapValType: string;
      switch (decl.kind) {
        case "bool":
          mapValType = "bool";
          break;
        case "int":
          mapValType = "i32";
          break;
        case "float":
          mapValType = "f32";
          break;
        case "string":
          mapValType = "String";
          break;
        case "string_list":
          mapValType = "Vec<String>";
          break;
        case "struct":
          mapValType = assertIdent(decl.struct_name, "struct");
          break;
        case "struct_list":
          mapValType = `Vec<${assertIdent(decl.struct_name, "struct")}>`;
          break;
        default:
          throw new StaticEvalError(`Scoped state is not supported for kind "${decl.kind}".`);
      }
      fields.push(`    pub ${field}: std::collections::HashMap<${mapKeyType}, ${mapValType}>,`);
      defaults.push(`            ${field}: std::collections::HashMap::new(),`);
      continue;
    }
    switch (decl.kind) {
      case "bool":
        fields.push(`    pub ${field}: bool,`);
        defaults.push(`            ${field}: ${decl.initial},`);
        break;
      case "int":
        fields.push(`    pub ${field}: i32,`);
        defaults.push(`            ${field}: ${Math.round(decl.initial)},`);
        break;
      case "float":
        fields.push(`    pub ${field}: f32,`);
        defaults.push(`            ${field}: ${formatFloat(decl.initial)},`);
        break;
      case "string":
        fields.push(`    pub ${field}: String,`);
        defaults.push(`            ${field}: ${escapeRustString(decl.initial)}.to_string(),`);
        break;
      case "string_list": {
        fields.push(`    pub ${field}: Vec<String>,`);
        const items = decl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
        defaults.push(`            ${field}: vec![${items}],`);
        break;
      }
      case "struct": {
        const structIdent = assertIdent(decl.struct_name, "struct");
        fields.push(`    pub ${field}: ${structIdent},`);
        defaults.push(`            ${field}: __draki_default_${field}(),`);
        break;
      }
      case "struct_list": {
        const structIdent = assertIdent(decl.struct_name, "struct");
        fields.push(`    pub ${field}: Vec<${structIdent}>,`);
        defaults.push(`            ${field}: __draki_default_${field}(),`);
        break;
      }
      case "markdown_items":
        fields.push(`    pub ${field}: String,`);
        defaults.push(`            ${field}: ${escapeRustString(decl.source)}.to_string(),`);
        break;
      case "qr_data":
        fields.push(`    pub ${field}: String,`);
        defaults.push(`            ${field}: ${escapeRustString(decl.payload)}.to_string(),`);
        break;
      case "text_editor":
        fields.push(`    pub ${field}: String,`);
        defaults.push(`            ${field}: ${escapeRustString(decl.initial)}.to_string(),`);
        break;
      case "combo_box": {
        fields.push(`    pub ${field}: Vec<String>,`);
        const items = decl.options.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
        defaults.push(`            ${field}: vec![${items}],`);
        break;
      }
      case "pane_grid":
        fields.push(`    pub ${field}: f32,`);
        defaults.push(`            ${field}: ${formatFloat(decl.ratio)},`);
        break;
    }
  }

  const hasMsg = collector.variants.length > 0;
  const updateParams = collector.updateParams;
  const updateNeedsPathname = collector.updateNeedsPathname;

  const msgEnumLines: string[] = [];
  const implMethods: string[] = [];

  if (hasMsg) {
    msgEnumLines.push(
      "    #[derive(Debug, Clone)]",
      "    #[allow(dead_code, clippy::enum_variant_names)]",
      `    pub enum ${messageIdent} {`,
      ...collector.variants.map((v) =>
        v.payloadParams && v.payloadParams.length > 0
          ? `        ${v.variantName}(${v.payloadParams.map((p) => p.type).join(", ")}),`
          : v.payloadType
            ? `        ${v.variantName}(${v.payloadType}),`
            : `        ${v.variantName},`,
      ),
      "    }",
    );

    const arms: string[] = [];
    for (const v of collector.variants) {
      const pat =
        v.payloadParams && v.payloadParams.length > 0
          ? `${messageIdent}::${v.variantName}(${v.payloadParams.map((p) => p.name).join(", ")})`
          : v.payloadType
            ? `${messageIdent}::${v.variantName}(v)`
            : `${messageIdent}::${v.variantName}`;
      if (collector.hasAsyncOps) {
        const retExpr =
          v.effectExprs.length === 0
            ? "draki_web_core::WebEffect::None"
            : v.effectExprs.length === 1
              ? v.effectExprs[0]!
              : `draki_web_core::WebEffect::Batch(vec![${v.effectExprs.join(", ")}])`;
        arms.push(
          `                ${pat} => {`,
          ...v.bodyLines.map((l) => `                    ${l}`),
          `                    ${retExpr}`,
          "                }",
        );
      } else {
        arms.push(
          `                ${pat} => {`,
          ...v.bodyLines.map((l) => `                    ${l}`),
          "                }",
        );
      }
    }

    const updateArgs = [
      "&mut self",
      `msg: ${messageIdent}`,
      ...updateParams.map((p) => `param_${assertIdent(p, "route param")}: &str`),
      ...(updateNeedsPathname ? ["route_pathname: &str"] : []),
    ];
    const updateSig = collector.hasAsyncOps
      ? `        pub fn update(${updateArgs.join(", ")}) -> draki_web_core::WebEffect<${messageIdent}> {`
      : `        pub fn update(${updateArgs.join(", ")}) {`;
    implMethods.push(updateSig, "            match msg {", ...arms, "            }", "        }");
  }

  const canDeriveDefault = collector.decls.every((decl) => {
    if (isScopedDecl(decl)) return true;
    switch (decl.kind) {
      case "bool":
        return decl.initial === false;
      case "int":
      case "float":
        return decl.initial === 0;
      case "string":
        return decl.initial === "";
      case "string_list":
        return decl.initial.length === 0;
      case "text_editor":
        return decl.initial === "";
      default:
        return false;
    }
  });

  const modLines = [
    "#[allow(dead_code)]",
    `pub mod ${modIdent} {`,
    ...structDefLines,
    `    #[derive(Debug${canDeriveDefault ? ", Default" : ""})]`,
    `    pub struct ${stateIdent} {`,
    ...fields.map((f) => `    ${f}`),
    "    }",
    ...(canDeriveDefault
      ? []
      : [
          "",
          `    impl Default for ${stateIdent} {`,
          "        fn default() -> Self {",
          "            Self {",
          ...defaults.map((d) => `    ${d}`),
          "            }",
          "        }",
          "    }",
        ]),
    ...(hasMsg
      ? ["", ...msgEnumLines, "", `    impl ${stateIdent} {`, ...implMethods, "    }"]
      : []),
    "}",
  ];

  return {
    code: modLines.join("\n"),
    hasMsg,
    updateParams,
    updateNeedsPathname,
  };
}
