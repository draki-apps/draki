import {
  StaticEvalError,
  toPascalCase,
  type EffectArgExpr,
  type IrExpr,
  type LocalStateDecl,
  type LocalStateOp,
  type LocalStructField,
  type LocalStructFieldKind,
  type LocalWidgetActionBinding,
} from "@draki/core";
import {
  assertIdent,
  emitStructFieldRustType,
  emitStructListLiteralExpr,
  emitStructLiteralExpr,
  escapeRustString,
  formatFloat,
  resolveNestedStructField,
} from "./emit/primitives.ts";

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

function formatSetterTemplate(template: string, varName = "v"): string {
  return template
    .split("{}")
    .map((part) => part.replace(/\{/g, "{{").replace(/\}/g, "}}"))
    .join(`{${varName}}`);
}

export interface EmittedMsgVariant {
  variantName: string;
  payloadType?: string;
  payloadTypes?: string[];
  bodyLines: string[];
  effectExprs: string[];
}

export type ActionPayloadArg =
  | { kind: "bool"; expr: IrExpr }
  | { kind: "int"; expr: IrExpr }
  | { kind: "float"; expr: IrExpr }
  | { kind: "usize"; expr: IrExpr }
  | { kind: "string"; expr: IrExpr }
  | { kind: "string_list"; expr: IrExpr }
  | {
      kind: "struct";
      structName: string;
      structFields: readonly LocalStructField[];
      expr: IrExpr;
    }
  | {
      kind: "struct_list";
      structName: string;
      structFields: readonly LocalStructField[];
      expr: IrExpr;
    };

export interface RegisteredActionInfo {
  variantName: string;
  indexVars: string[];
  keyExprs: IrExpr[];
  dynamicArgs: ActionPayloadArg[];
}

interface ScopeAccess {
  idxParamOf: (idxVar: string) => string;
  keyParamRef: (keyExpr: IrExpr) => string;
  keyParamOwned: (keyExpr: IrExpr) => string;
}

function isStaticPrimitiveStructFieldLiteral(
  expr: IrExpr,
  kind: Exclude<LocalStructFieldKind, "struct" | "struct_list">,
): boolean {
  switch (kind) {
    case "bool":
      return expr.kind === "literal_bool";
    case "int":
    case "float":
      return expr.kind === "literal_number";
    case "string":
      return expr.kind === "literal_string";
    case "string_list":
      return expr.kind === "literal_string_list";
  }
}

function emitStaticPrimitiveStructFieldLiteral(
  expr: IrExpr,
  kind: Exclude<LocalStructFieldKind, "struct" | "struct_list">,
): string {
  switch (kind) {
    case "bool":
      return String((expr as Extract<IrExpr, { kind: "literal_bool" }>).value);
    case "int":
      return `${Math.round((expr as Extract<IrExpr, { kind: "literal_number" }>).value)}`;
    case "float":
      return formatFloat((expr as Extract<IrExpr, { kind: "literal_number" }>).value);
    case "string":
      return `${escapeRustString((expr as Extract<IrExpr, { kind: "literal_string" }>).value)}.to_string()`;
    case "string_list": {
      const values = (expr as Extract<IrExpr, { kind: "literal_string_list" }>).values;
      if (values.length === 0) return "Vec::new()";
      const items = values.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
      return `vec![${items}]`;
    }
  }
}

function resolveStructPathInFields(
  fields: readonly LocalStructField[],
  opField: string,
  structField: string,
  fieldPath?: readonly string[],
): { fieldMeta: LocalStructField; targetPath: string } {
  const rawSegments =
    fieldPath && fieldPath.length > 0 ? fieldPath : structField.split(".");
  if (rawSegments.length === 0 || rawSegments.some((s) => s.length === 0)) {
    throw new StaticEvalError(
      `Invalid struct field path "${structField}" on useUiState("${opField}").`,
    );
  }
  const validated = rawSegments.map((seg) => assertIdent(seg, "struct field"));
  const fieldMeta = resolveNestedStructField(fields, validated);
  if (!fieldMeta) {
    throw new StaticEvalError(
      `Unknown struct field "${validated.join(".")}" on useUiState("${opField}").`,
    );
  }
  return { fieldMeta, targetPath: validated.join(".") };
}

function lookupFieldExprInRecord(
  record: Record<string, IrExpr>,
  field: LocalStructField,
  label: string,
): IrExpr {
  const raw = Object.prototype.hasOwnProperty.call(record, field.rust_name)
    ? record[field.rust_name]
    : record[field.name];
  if (!raw) {
    throw new StaticEvalError(`${label} is missing required field "${field.rust_name}".`);
  }
  return raw;
}

function collectStructFieldDynamicArgs(
  expr: IrExpr,
  field: LocalStructField,
  dynamicArgs: ActionPayloadArg[],
  label: string,
): void {
  if (field.kind === "struct") {
    if (!field.struct_name || !field.struct_fields) {
      throw new StaticEvalError(
        `${label} struct field "${field.rust_name}" is missing struct metadata.`,
      );
    }
    if (expr.kind === "literal_struct") {
      for (const child of field.struct_fields) {
        const childExpr = lookupFieldExprInRecord(expr.fields, child, label);
        collectStructFieldDynamicArgs(childExpr, child, dynamicArgs, label);
      }
      return;
    }
    dynamicArgs.push({
      kind: "struct",
      structName: field.struct_name,
      structFields: field.struct_fields,
      expr,
    });
    return;
  }
  if (field.kind === "struct_list") {
    if (!field.struct_name || !field.struct_fields) {
      throw new StaticEvalError(
        `${label} struct_list field "${field.rust_name}" is missing struct metadata.`,
      );
    }
    if (expr.kind === "literal_struct_list") {
      for (const row of expr.items) {
        for (const child of field.struct_fields) {
          const childExpr = lookupFieldExprInRecord(row, child, label);
          collectStructFieldDynamicArgs(childExpr, child, dynamicArgs, label);
        }
      }
      return;
    }
    dynamicArgs.push({
      kind: "struct_list",
      structName: field.struct_name,
      structFields: field.struct_fields,
      expr,
    });
    return;
  }
  if (!isStaticPrimitiveStructFieldLiteral(expr, field.kind)) {
    dynamicArgs.push({ kind: field.kind, expr });
  }
}

function normalizeStructFieldExpr(
  expr: IrExpr,
  field: LocalStructField,
  label: string,
): unknown {
  if (field.kind === "struct") {
    if (expr.kind === "literal_struct" && field.struct_fields) {
      const normFields: Record<string, unknown> = {};
      for (const child of field.struct_fields) {
        const childExpr = lookupFieldExprInRecord(expr.fields, child, label);
        normFields[child.rust_name] = normalizeStructFieldExpr(childExpr, child, label);
      }
      return {
        kind: "literal_struct",
        struct_name: field.struct_name,
        fields: normFields,
      };
    }
    return { dyn: "struct", struct_name: field.struct_name };
  }
  if (field.kind === "struct_list") {
    if (expr.kind === "literal_struct_list" && field.struct_fields) {
      const normItems = expr.items.map((row) => {
        const normRow: Record<string, unknown> = {};
        for (const child of field.struct_fields!) {
          const childExpr = lookupFieldExprInRecord(row, child, label);
          normRow[child.rust_name] = normalizeStructFieldExpr(childExpr, child, label);
        }
        return normRow;
      });
      return {
        kind: "literal_struct_list",
        struct_name: field.struct_name,
        items: normItems,
      };
    }
    return { dyn: "struct_list", struct_name: field.struct_name };
  }
  return isStaticPrimitiveStructFieldLiteral(expr, field.kind) ? expr : { dyn: field.kind };
}

function emitStructFieldValueExpr(
  expr: IrExpr,
  field: LocalStructField,
  nextDynamicParam: () => string,
  label: string,
): string {
  if (field.kind === "struct") {
    if (!field.struct_name || !field.struct_fields) {
      throw new StaticEvalError(
        `${label} struct field "${field.rust_name}" is missing struct metadata.`,
      );
    }
    if (expr.kind === "literal_struct") {
      const structIdent = assertIdent(field.struct_name, "struct name");
      const assigns = field.struct_fields.map((child) => {
        const childIdent = assertIdent(child.rust_name, "struct field");
        const childExpr = lookupFieldExprInRecord(expr.fields, child, label);
        return `${childIdent}: ${emitStructFieldValueExpr(childExpr, child, nextDynamicParam, label)}`;
      });
      return `${structIdent} { ${assigns.join(", ")} }`;
    }
    return nextDynamicParam();
  }
  if (field.kind === "struct_list") {
    if (!field.struct_name || !field.struct_fields) {
      throw new StaticEvalError(
        `${label} struct_list field "${field.rust_name}" is missing struct metadata.`,
      );
    }
    if (expr.kind === "literal_struct_list") {
      if (expr.items.length === 0) return "Vec::new()";
      const structIdent = assertIdent(field.struct_name, "struct name");
      const emittedItems = expr.items.map((row) => {
        const assigns = field.struct_fields!.map((child) => {
          const childIdent = assertIdent(child.rust_name, "struct field");
          const childExpr = lookupFieldExprInRecord(row, child, label);
          return `${childIdent}: ${emitStructFieldValueExpr(childExpr, child, nextDynamicParam, label)}`;
        });
        return `${structIdent} { ${assigns.join(", ")} }`;
      });
      return `vec![${emittedItems.join(", ")}]`;
    }
    return nextDynamicParam();
  }
  return isStaticPrimitiveStructFieldLiteral(expr, field.kind)
    ? emitStaticPrimitiveStructFieldLiteral(expr, field.kind)
    : nextDynamicParam();
}

function rustTypeForActionPayloadArg(arg: ActionPayloadArg): string {
  switch (arg.kind) {
    case "bool":
      return "bool";
    case "int":
      return "i32";
    case "float":
      return "f32";
    case "usize":
      return "usize";
    case "string":
      return "String";
    case "string_list":
      return "Vec<String>";
    case "struct":
      return assertIdent(arg.structName, "struct name");
    case "struct_list":
      return `Vec<${assertIdent(arg.structName, "struct name")}>`;
  }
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
      case "push_literal":
      case "push_from":
      case "push_struct": return sanitizeVariantSeed(`Push_${only.field}`);
      case "remove_at": return sanitizeVariantSeed(`Remove_${only.field}`);
      case "set_struct_field":
        return sanitizeVariantSeed(`Set_${only.field}_${only.struct_field}`);
      case "toggle_struct_field":
      case "toggle_struct_at":
        return sanitizeVariantSeed(`Toggle_${only.field}_${only.struct_field}`);
      case "reset_struct":
      case "reset_struct_list":
        return sanitizeVariantSeed(`Reset_${only.field}`);
      case "update_struct_at":
        return sanitizeVariantSeed(`Update_${only.field}`);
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

  constructor(
    public readonly decls: readonly LocalStateDecl[],
    private readonly messageType = "Message",
  ) {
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

  private initialStructExpr(decl: Extract<LocalStateDecl, { kind: "struct" }>): string {
    return emitStructLiteralExpr(decl.struct_name, decl.fields, decl.initial);
  }

  private initialStructListExpr(
    decl: Extract<LocalStateDecl, { kind: "struct_list" }>,
  ): string {
    return emitStructListLiteralExpr(decl.struct_name, decl.fields, decl.initial);
  }

  private emitScopedStateRead(
    decl: LocalStateDecl,
    field: string,
    keyParam: string,
    asOwnedString: boolean,
  ): string {
    switch (decl.kind) {
      case "string":
        return `self.${field}.get(&${keyParam}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)}).to_string()`;
      case "string_list":
        if (asOwnedString) {
          return `self.${field}.get(&${keyParam}).map(|v| v.join(",")).unwrap_or_else(|| ${escapeRustString(decl.initial.join(","))}.to_string())`;
        }
        return decl.initial.length === 0
          ? `self.${field}.get(&${keyParam}).cloned().unwrap_or_default()`
          : `self.${field}.get(&${keyParam}).cloned().unwrap_or_else(|| vec![${decl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}])`;
      case "bool":
        return `self.${field}.get(&${keyParam}).copied().unwrap_or(${decl.initial}).to_string()`;
      case "int":
        return `self.${field}.get(&${keyParam}).copied().unwrap_or(${Math.round(decl.initial)}).to_string()`;
      case "float":
        return `self.${field}.get(&${keyParam}).copied().unwrap_or(${formatFloat(decl.initial)}).to_string()`;
      case "struct":
        return `format!("{:?}", self.${field}.get(&${keyParam}).cloned().unwrap_or_else(|| ${this.initialStructExpr(decl)}))`;
      case "struct_list":
        return `format!("{:?}", self.${field}.get(&${keyParam}).cloned().unwrap_or_else(|| ${this.initialStructListExpr(decl)}))`;
      default:
        return `self.${field}.to_string()`;
    }
  }

  private resolveEffectArgScopeRef(
    decl: LocalStateDecl,
    arg: Extract<EffectArgExpr, { kind: "state" }>,
    scope?: ScopeAccess,
  ): string | undefined {
    if (!scope) return undefined;
    if ("scoped_by_key" in decl && decl.scoped_by_key && arg.key_expr) {
      return scope.keyParamRef(arg.key_expr);
    }
    if ("scoped_by_index" in decl && decl.scoped_by_index && arg.index_var) {
      return scope.idxParamOf(arg.index_var);
    }
    return undefined;
  }

  private emitEffectArgExpr(arg: EffectArgExpr, scope?: ScopeAccess): string {
    switch (arg.kind) {
      case "string":
        return `${escapeRustString(arg.value)}.to_string()`;
      case "number":
        return Number.isInteger(arg.value) ? String(arg.value) : formatFloat(arg.value);
      case "boolean":
        return String(arg.value);
      case "state": {
        const field = assertIdent(arg.field, "state field");
        const decl = this.getDecl(field);
        const scopeRef = this.resolveEffectArgScopeRef(decl, arg, scope);
        if (scopeRef !== undefined) {
          return this.emitScopedStateRead(decl, field, scopeRef, false);
        }
        if (decl.kind === "string" || decl.kind === "string_list") {
          return `self.${field}.clone()`;
        }
        if (decl.kind === "struct" || decl.kind === "struct_list") {
          return `format!("{:?}", self.${field})`;
        }
        if (decl.kind === "text_editor") return `self.${field}.text().to_string()`;
        return `self.${field}.to_string()`;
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

  private emitEffectArgAsString(arg: EffectArgExpr, scope?: ScopeAccess): string {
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
        const scopeRef = this.resolveEffectArgScopeRef(decl, arg, scope);
        if (scopeRef !== undefined) {
          return this.emitScopedStateRead(decl, field, scopeRef, true);
        }
        switch (decl.kind) {
          case "string":
          case "markdown_items":
          case "qr_data":
            return `self.${field}.clone()`;
          case "text_editor":
            return `self.${field}.text().to_string()`;
          case "string_list":
          case "combo_box":
            return `self.${field}.join(",")`;
          case "struct":
          case "struct_list":
            return `format!("{:?}", self.${field})`;
          case "bool":
          case "int":
          case "float":
          case "pane_grid":
            return `self.${field}.to_string()`;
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

  private emitEffectArgAsStrRef(arg: EffectArgExpr, scope?: ScopeAccess): string {
    const raw = this.emitEffectArgAsString(arg, scope);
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
    scope?: ScopeAccess,
  ): { expr: string; nativeTypeMatchesHint: boolean } {
    const readNumericOrBoolState = (
      field: string,
      decl: LocalStateDecl,
    ): { boolExpr?: string; intExpr?: string; floatExpr?: string } => {
      if (arg.kind === "state") {
        const scopeRef = this.resolveEffectArgScopeRef(decl, arg, scope);
        if (scopeRef !== undefined) {
          if (decl.kind === "bool") {
            return { boolExpr: `self.${field}.get(&${scopeRef}).copied().unwrap_or(${decl.initial})` };
          }
          if (decl.kind === "int") {
            return { intExpr: `self.${field}.get(&${scopeRef}).copied().unwrap_or(${Math.round(decl.initial)})` };
          }
          if (decl.kind === "float") {
            const val = `self.${field}.get(&${scopeRef}).copied().unwrap_or(${formatFloat(decl.initial)})`;
            return {
              floatExpr: `{ let __v = ${val}; if __v.is_finite() { __v.to_string() } else { super::__draki_json_string(&__v.to_string()) } }`,
            };
          }
          return {};
        }
      }
      if (decl.kind === "bool") return { boolExpr: `self.${field}` };
      if (decl.kind === "int") return { intExpr: `self.${field}` };
      if (decl.kind === "float") {
        return {
          floatExpr: `if self.${field}.is_finite() { self.${field}.to_string() } else { super::__draki_json_string(&self.${field}.to_string()) }`,
        };
      }
      return {};
    };

    if (hint === "str") {
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, scope)})`,
        nativeTypeMatchesHint: true,
      };
    }
    if (hint === "bool") {
      if (arg.kind === "boolean") {
        return { expr: String(arg.value), nativeTypeMatchesHint: true };
      }
      if (arg.kind === "state") {
        const field = assertIdent(arg.field, "state field");
        const r = readNumericOrBoolState(field, this.getDecl(field));
        if (r.boolExpr) return { expr: r.boolExpr, nativeTypeMatchesHint: true };
      }
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, scope)})`,
        nativeTypeMatchesHint: false,
      };
    }
    if (hint === "num" || hint === "int" || hint === "float") {
      if (arg.kind === "number") {
        return { expr: emitJsonNumberLiteralExpr(arg.value), nativeTypeMatchesHint: true };
      }
      if (arg.kind === "state") {
        const field = assertIdent(arg.field, "state field");
        const r = readNumericOrBoolState(field, this.getDecl(field));
        if (r.intExpr) return { expr: r.intExpr, nativeTypeMatchesHint: true };
        if (r.floatExpr) return { expr: r.floatExpr, nativeTypeMatchesHint: true };
      }
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, scope)})`,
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
      const r = readNumericOrBoolState(field, this.getDecl(field));
      if (r.boolExpr) return { expr: r.boolExpr, nativeTypeMatchesHint: true };
      if (r.intExpr) return { expr: r.intExpr, nativeTypeMatchesHint: true };
      if (r.floatExpr) return { expr: r.floatExpr, nativeTypeMatchesHint: true };
    }
    return {
      expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, scope)})`,
      nativeTypeMatchesHint: true,
    };
  }

  private emitI18nPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    scope?: ScopeAccess,
  ): string | null {
    if (op.command === "set_locale" && op.args.length >= 1) {
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}))`;
    }
    if (op.command === "clear_overrides") {
      if (op.args.length === 0) return '"{}".to_string()';
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}))`;
    }
    if (op.command === "load_json" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"json\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}))`;
    }
    if (op.command === "load_file" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"path\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}))`;
    }
    if (op.command === "set_override" && op.args.length >= 3) {
      return `format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, scope)}))`;
    }
    if (op.command === "remove_override" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"key\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}))`;
    }
    if (op.command === "resolve" && op.args.length >= 1 && (op.args.length - 1) % 2 === 0) {
      const keyExpr = `super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)})`;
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
          const val = this.emitI18nJsonValueExpr(valArg, parsedKey.hint, scope);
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
          const val = this.emitI18nJsonValueExpr(valArg, undefined, scope);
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
        fmtArgs.push(`super::__draki_json_string(${this.emitEffectArgAsStrRef(pair.keyArg, scope)})`);
        fmtArgs.push(pair.val.expr);
      }
      const fmt = `{{"key":{},"args":[${entries.join(",")}]}}`;
      return `format!(${escapeRustString(fmt)}, ${fmtArgs.join(", ")})`;
    }
    return null;
  }

  private emitPluginPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    scope?: ScopeAccess,
  ): string {
    if (op.plugin === "i18n") {
      const i18nExpr = this.emitI18nPayloadExpr(op, scope);
      if (i18nExpr !== null) return i18nExpr;
    }
    if (op.plugin === "notification" && op.command === "send") {
      if (op.args.length === 0) return '"{}".to_string()';
      if (op.args.length === 1) {
        return `format!("{{\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}))`;
      }
      return `format!("{{\\"title\\":{},\\"body\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}))`;
    }
    if (op.plugin === "dialog" && op.args.length === 0) {
      return '"{}".to_string()';
    }
    if (op.plugin === "multi-window") {
      if (op.command === "open" && op.args.length >= 9) {
        return `format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, scope)}), ${this.emitEffectArgExpr(op.args[3]!, scope)}, ${this.emitEffectArgExpr(op.args[4]!, scope)}, ${this.emitEffectArgExpr(op.args[5]!, scope)}, ${this.emitEffectArgExpr(op.args[6]!, scope)}, ${this.emitEffectArgExpr(op.args[7]!, scope)}, ${this.emitEffectArgExpr(op.args[8]!, scope)})`;
      }
      if ((op.command === "close" || op.command === "focus") && op.args.length >= 1) {
        return `format!("{{\\"label\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}))`;
      }
      if (op.command === "navigate" && op.args.length >= 2) {
        return `format!("{{\\"label\\":{},\\"route\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}))`;
      }
      if (op.command === "set_title" && op.args.length >= 2) {
        return `format!("{{\\"label\\":{},\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}))`;
      }
      if (op.command === "set_size" && op.args.length >= 3) {
        return `format!("{{\\"label\\":{},\\"width\\":{},\\"height\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), ${this.emitEffectArgExpr(op.args[1]!, scope)}, ${this.emitEffectArgExpr(op.args[2]!, scope)})`;
      }
      if (op.command === "set_position" && op.args.length >= 3) {
        return `format!("{{\\"label\\":{},\\"x\\":{},\\"y\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), ${this.emitEffectArgExpr(op.args[1]!, scope)}, ${this.emitEffectArgExpr(op.args[2]!, scope)})`;
      }
      if (op.command === "set_visible" && op.args.length >= 2) {
        return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), ${this.emitEffectArgExpr(op.args[1]!, scope)})`;
      }
      if (op.command === "set_always_on_top" && op.args.length >= 2) {
        return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), ${this.emitEffectArgExpr(op.args[1]!, scope)})`;
      }
      if (op.command === "broadcast" && op.args.length >= 3) {
        return `format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, scope)}))`;
      }
      if (op.command === "send_message" && op.args.length >= 4) {
        return `format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, scope)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[3]!, scope)}))`;
      }
    }
    if (op.args.length === 0) return "String::new()";
    if (op.args.length === 1) return this.emitEffectArgAsString(op.args[0]!, scope);
    return `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((a) => this.emitEffectArgAsString(a, scope)).join(", ")})`;
  }

  private ensureClipboardReadVariant(targetField: string): string {
    const existing = this.clipReadVariantByField.get(targetField);
    if (existing) return existing;

    this.getDecl(targetField);
    const variantName = this.allocateVariantName(`Clipboard_${targetField}`);
    this.variants.push({
      variantName,
      payloadType: "Option<String>",
      bodyLines: ["if let Some(text) = v {", `    self.${targetField} = text;`, "}"],
      effectExprs: [],
    });
    this.clipReadVariantByField.set(targetField, variantName);
    return variantName;
  }

  private ensurePluginResultVariant(targetField: string): string {
    const existing = this.pluginResultVariantByField.get(targetField);
    if (existing) return existing;

    this.getDecl(targetField);
    const variantName = this.allocateVariantName(`Plugin_result_${targetField}`);
    this.variants.push({
      variantName,
      payloadType: "Option<String>",
      bodyLines: ["if let Some(value) = v {", `    self.${targetField} = value;`, "}"],
      effectExprs: [],
    });
    this.pluginResultVariantByField.set(targetField, variantName);
    return variantName;
  }

  private initialListExpr(decl: Extract<LocalStateDecl, { kind: "string_list" }>): string {
    if (decl.initial.length === 0) return "Vec::new()";
    const items = decl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
    return `vec![${items}]`;
  }

  private resolveOpOwnedScope(
    decl: LocalStateDecl | undefined,
    indexVar: string | undefined,
    keyExpr: IrExpr | undefined,
    scope: ScopeAccess,
  ): string | undefined {
    if (!decl) return undefined;
    if ("scoped_by_key" in decl && decl.scoped_by_key && keyExpr) {
      return scope.keyParamOwned(keyExpr);
    }
    if ("scoped_by_index" in decl && decl.scoped_by_index && indexVar) {
      return scope.idxParamOf(indexVar);
    }
    return undefined;
  }

  private resolveIndexExpr(
    expr: IrExpr,
    scope: ScopeAccess,
    nextDynamicParam: () => string,
  ): string {
    if (expr.kind === "literal_number") {
      return String(Math.max(0, Math.trunc(expr.value)));
    }
    if (expr.kind === "loop_index") {
      return scope.idxParamOf(expr.var_name);
    }
    return nextDynamicParam();
  }

  private emitSingleOp(
    op: LocalStateOp,
    scope: ScopeAccess,
    nextDynamicParam: () => string,
  ): { bodyLines: string[]; effectExpr?: string } {
    switch (op.op) {
      case "set_bool": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return { bodyLines: [`self.${field}.insert(${scopeKey}, ${op.value});`] };
        }
        return { bodyLines: [`self.${field} = ${op.value};`] };
      }
      case "toggle": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey =
          decl?.kind === "bool"
            ? this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope)
            : undefined;
        if (decl?.kind === "bool" && scopeKey !== undefined) {
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${scopeKey}).or_insert(${decl.initial});`,
              "*__entry = !*__entry;",
            ],
          };
        }
        return { bodyLines: [`self.${field} = !self.${field};`] };
      }
      case "set_number": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}`;
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return { bodyLines: [`self.${field}.insert(${scopeKey}, ${lit});`] };
        }
        return { bodyLines: [`self.${field} = ${lit};`] };
      }
      case "inc": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        const scopeKey =
          decl.kind === "int" || decl.kind === "float"
            ? this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope)
            : undefined;
        if ((decl.kind === "int" || decl.kind === "float") && scopeKey !== undefined) {
          const initLit =
            decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}`;
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${scopeKey}).or_insert(${initLit});`,
              `*__entry += ${lit};`,
            ],
          };
        }
        return { bodyLines: [`self.${field} += ${lit};`] };
      }
      case "dec": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        const scopeKey =
          decl.kind === "int" || decl.kind === "float"
            ? this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope)
            : undefined;
        if ((decl.kind === "int" || decl.kind === "float") && scopeKey !== undefined) {
          const initLit =
            decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}`;
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${scopeKey}).or_insert(${initLit});`,
              `*__entry -= ${lit};`,
            ],
          };
        }
        return { bodyLines: [`self.${field} -= ${lit};`] };
      }
      case "set_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [
              `self.${field}.insert(${scopeKey}, ${escapeRustString(op.value)}.to_string());`,
            ],
          };
        }
        return { bodyLines: [`self.${field} = ${escapeRustString(op.value)}.to_string();`] };
      }
      case "clear_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [`self.${field}.insert(${scopeKey}, String::new());`],
          };
        }
        return { bodyLines: [`self.${field}.clear();`] };
      }
      case "cycle_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        if (op.options.length === 0) {
          throw new StaticEvalError(`cycle_string on "${field}" requires at least one option.`);
        }
        const list = op.options.map(escapeRustString).join(", ");
        if (decl?.kind === "string" && decl.scoped_by_key && op.key_expr) {
          const keyRef = scope.keyParamRef(op.key_expr);
          const keyOwned = scope.keyParamOwned(op.key_expr);
          return {
            bodyLines: [
              `let options: &[&str] = &[${list}];`,
              `let cur = self.${field}.get(&${keyRef}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)});`,
              `let next_idx = options.iter().position(|&s| s == cur).map_or(0, |i| (i + 1) % options.len());`,
              `self.${field}.insert(${keyOwned}, options[next_idx].to_string());`,
            ],
          };
        }
        if (decl?.kind === "string" && decl.scoped_by_index && op.index_var) {
          const idx = scope.idxParamOf(op.index_var);
          return {
            bodyLines: [
              `let options: &[&str] = &[${list}];`,
              `let cur = self.${field}.get(&${idx}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)});`,
              `let next_idx = options.iter().position(|&s| s == cur).map_or(0, |i| (i + 1) % options.len());`,
              `self.${field}.insert(${idx}, options[next_idx].to_string());`,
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
      case "push_literal": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey =
          decl?.kind === "string_list"
            ? this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope)
            : undefined;
        if (decl?.kind === "string_list" && scopeKey !== undefined) {
          const initVec = this.initialListExpr(decl);
          return {
            bodyLines: [
              `self.${field}.entry(${scopeKey}).or_insert_with(|| ${initVec}).push(${escapeRustString(op.value)}.to_string());`,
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
        const targetDecl = this.declMap.get(field);
        const sourceDecl = this.declMap.get(sourceField);
        const sourceScopeRef =
          sourceDecl?.kind === "string" && sourceDecl.scoped_by_key && op.source_key_expr
            ? scope.keyParamRef(op.source_key_expr)
            : sourceDecl?.kind === "string" && sourceDecl.scoped_by_index && op.source_index_var
              ? scope.idxParamOf(op.source_index_var)
              : undefined;
        const targetScopeKey =
          targetDecl?.kind === "string_list"
            ? this.resolveOpOwnedScope(targetDecl, op.index_var, op.key_expr, scope)
            : undefined;

        if (targetScopeKey === undefined && sourceScopeRef === undefined) {
          const lines: string[] = [];
          if (op.trim) {
            lines.push(`let trimmed = self.${sourceField}.trim();`);
            if (op.skip_empty) {
              lines.push("if !trimmed.is_empty() {");
              lines.push(`    self.${field}.push(trimmed.to_string());`);
              lines.push("}");
            } else {
              lines.push(`self.${field}.push(trimmed.to_string());`);
            }
          } else {
            lines.push(`self.${field}.push(self.${sourceField}.clone());`);
          }
          return { bodyLines: lines };
        }

        const lines: string[] = [];
        const srcExpr =
          sourceScopeRef !== undefined && sourceDecl?.kind === "string"
            ? `self.${sourceField}.get(&${sourceScopeRef}).map(|s| s.as_str()).unwrap_or(${escapeRustString(sourceDecl.initial)}).to_string()`
            : `self.${sourceField}.clone()`;
        lines.push(`let __src = ${srcExpr};`);
        const pushExpr = (valExpr: string) =>
          targetScopeKey !== undefined && targetDecl?.kind === "string_list"
            ? `self.${field}.entry(${targetScopeKey}).or_insert_with(|| ${this.initialListExpr(targetDecl)}).push(${valExpr});`
            : `self.${field}.push(${valExpr});`;
        if (op.trim) {
          lines.push("let trimmed = __src.trim();");
          if (op.skip_empty) {
            lines.push("if !trimmed.is_empty() {");
            lines.push(`    ${pushExpr("trimmed.to_string()")}`);
            lines.push("}");
          } else {
            lines.push(pushExpr("trimmed.to_string()"));
          }
        } else {
          lines.push(pushExpr("__src"));
        }
        return { bodyLines: lines };
      }
      case "clear_list": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [`self.${field}.insert(${scopeKey}, Vec::new());`],
          };
        }
        return { bodyLines: [`self.${field}.clear();`] };
      }
      case "remove_at": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const removeIdx =
          op.index_literal !== undefined
            ? String(Math.max(0, Math.trunc(op.index_literal)))
            : op.index_var !== undefined
              ? scope.idxParamOf(op.index_var)
              : op.index_expr !== undefined
                ? this.resolveIndexExpr(op.index_expr, scope, nextDynamicParam)
                : undefined;
        if (removeIdx === undefined) {
          throw new StaticEvalError(
            `Indexed removeAt(idx) on "${field}" requires a literal index, loop index variable, or numeric expression.`,
          );
        }
        const guardCond = (listExpr: string) =>
          removeIdx === "0" ? `!${listExpr}.is_empty()` : `${removeIdx} < ${listExpr}.len()`;
        if (decl?.kind === "string_list" || decl?.kind === "struct_list") {
          const scopeKey = this.resolveOpOwnedScope(decl, op.scope_index_var, op.key_expr, scope);
          if (scopeKey !== undefined) {
            const initVec =
              decl.kind === "string_list"
                ? this.initialListExpr(decl)
                : this.initialStructListExpr(decl);
            return {
              bodyLines: [
                `let __list = self.${field}.entry(${scopeKey}).or_insert_with(|| ${initVec});`,
                `if ${guardCond("__list")} {`,
                `    __list.remove(${removeIdx});`,
                "}",
              ],
            };
          }
        }
        return {
          bodyLines: [
            `if ${guardCond(`self.${field}`)} {`,
            `    self.${field}.remove(${removeIdx});`,
            "}",
          ],
        };
      }
      case "set_expr": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const valParam = nextDynamicParam();
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [`self.${field}.insert(${scopeKey}, ${valParam});`],
          };
        }
        return { bodyLines: [`self.${field} = ${valParam};`] };
      }
      case "set_struct": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct") {
          throw new StaticEvalError(
            `set_struct on "${field}" requires a struct useUiState decl, got "${decl.kind}".`,
          );
        }
        const rootField: LocalStructField = {
          name: decl.id,
          rust_name: decl.id,
          kind: "struct",
          struct_name: decl.struct_name,
          struct_fields: decl.fields,
        };
        const valExpr = emitStructFieldValueExpr(
          op.value,
          rootField,
          nextDynamicParam,
          `set_struct on "${field}"`,
        );
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return { bodyLines: [`self.${field}.insert(${scopeKey}, ${valExpr});`] };
        }
        return { bodyLines: [`self.${field} = ${valExpr};`] };
      }
      case "set_struct_field": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct") {
          throw new StaticEvalError(
            `set_struct_field on "${field}" requires a struct useUiState decl, got "${decl.kind}".`,
          );
        }
        const { fieldMeta, targetPath } = resolveStructPathInFields(
          decl.fields,
          field,
          op.struct_field,
          op.field_path,
        );
        const valExpr = emitStructFieldValueExpr(
          op.value,
          fieldMeta,
          nextDynamicParam,
          `set_struct_field("${targetPath}") on "${field}"`,
        );
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          const initExpr = this.initialStructExpr(decl);
          return {
            bodyLines: [
              `self.${field}.entry(${scopeKey}).or_insert_with(|| ${initExpr}).${targetPath} = ${valExpr};`,
            ],
          };
        }
        return { bodyLines: [`self.${field}.${targetPath} = ${valExpr};`] };
      }
      case "toggle_struct_field": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct") {
          throw new StaticEvalError(
            `toggle_struct_field on "${field}" requires a struct useUiState decl, got "${decl.kind}".`,
          );
        }
        const { fieldMeta, targetPath } = resolveStructPathInFields(
          decl.fields,
          field,
          op.struct_field,
          op.field_path,
        );
        if (fieldMeta.kind !== "bool") {
          throw new StaticEvalError(
            `toggle_struct_field("${targetPath}") on "${field}" requires a bool struct field.`,
          );
        }
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          const initExpr = this.initialStructExpr(decl);
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${scopeKey}).or_insert_with(|| ${initExpr});`,
              `__entry.${targetPath} = !__entry.${targetPath};`,
            ],
          };
        }
        return {
          bodyLines: [`self.${field}.${targetPath} = !self.${field}.${targetPath};`],
        };
      }
      case "reset_struct": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct") {
          throw new StaticEvalError(
            `reset_struct on "${field}" requires a struct useUiState decl, got "${decl.kind}".`,
          );
        }
        const initExpr = this.initialStructExpr(decl);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return { bodyLines: [`self.${field}.insert(${scopeKey}, ${initExpr});`] };
        }
        return { bodyLines: [`self.${field} = ${initExpr};`] };
      }
      case "push_struct": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `push_struct on "${field}" requires a struct_list useUiState decl, got "${decl.kind}".`,
          );
        }
        const structIdent = assertIdent(decl.struct_name, "struct name");
        const fieldAssigns: string[] = [];
        for (const f of decl.fields) {
          const fIdent = assertIdent(f.rust_name, "struct field");
          const rawExpr = lookupFieldExprInRecord(
            op.fields,
            f,
            `push_struct on "${field}"`,
          );
          const valExpr = emitStructFieldValueExpr(
            rawExpr,
            f,
            nextDynamicParam,
            `push_struct on "${field}"`,
          );
          fieldAssigns.push(`${fIdent}: ${valExpr}`);
        }
        const structExpr = `${structIdent} { ${fieldAssigns.join(", ")} }`;
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          const initVec = this.initialStructListExpr(decl);
          return {
            bodyLines: [
              `self.${field}.entry(${scopeKey}).or_insert_with(|| ${initVec}).push(${structExpr});`,
            ],
          };
        }
        return { bodyLines: [`self.${field}.push(${structExpr});`] };
      }
      case "update_struct_at": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `update_struct_at on "${field}" requires a struct_list useUiState decl, got "${decl.kind}".`,
          );
        }
        const idxExpr = this.resolveIndexExpr(op.index, scope, nextDynamicParam);
        const assignLines: string[] = [];
        for (const f of decl.fields) {
          const rawExpr = Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
            ? op.fields[f.rust_name]
            : op.fields[f.name];
          if (!rawExpr) continue;
          const fIdent = assertIdent(f.rust_name, "struct field");
          const valExpr = emitStructFieldValueExpr(
            rawExpr,
            f,
            nextDynamicParam,
            `update_struct_at on "${field}"`,
          );
          assignLines.push(`    __item.${fIdent} = ${valExpr};`);
        }
        for (const nf of op.nested_fields ?? []) {
          const { fieldMeta, targetPath } = resolveStructPathInFields(
            decl.fields,
            field,
            nf.struct_field,
            nf.field_path,
          );
          const valExpr = emitStructFieldValueExpr(
            nf.value,
            fieldMeta,
            nextDynamicParam,
            `update_struct_at("${targetPath}") on "${field}"`,
          );
          assignLines.push(`    __item.${targetPath} = ${valExpr};`);
        }
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          const initVec = this.initialStructListExpr(decl);
          return {
            bodyLines: [
              `let __list = self.${field}.entry(${scopeKey}).or_insert_with(|| ${initVec});`,
              `if let Some(__item) = __list.get_mut(${idxExpr}) {`,
              ...assignLines,
              "}",
            ],
          };
        }
        return {
          bodyLines: [
            `if let Some(__item) = self.${field}.get_mut(${idxExpr}) {`,
            ...assignLines,
            "}",
          ],
        };
      }
      case "toggle_struct_at": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `toggle_struct_at on "${field}" requires a struct_list useUiState decl, got "${decl.kind}".`,
          );
        }
        const { fieldMeta, targetPath } = resolveStructPathInFields(
          decl.fields,
          field,
          op.struct_field,
          op.field_path,
        );
        if (fieldMeta.kind !== "bool") {
          throw new StaticEvalError(
            `toggle_struct_at("${targetPath}") on "${field}" requires a bool struct field.`,
          );
        }
        const idxExpr = this.resolveIndexExpr(op.index, scope, nextDynamicParam);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          const initVec = this.initialStructListExpr(decl);
          return {
            bodyLines: [
              `let __list = self.${field}.entry(${scopeKey}).or_insert_with(|| ${initVec});`,
              `if let Some(__item) = __list.get_mut(${idxExpr}) {`,
              `    __item.${targetPath} = !__item.${targetPath};`,
              "}",
            ],
          };
        }
        return {
          bodyLines: [
            `if let Some(__item) = self.${field}.get_mut(${idxExpr}) {`,
            `    __item.${targetPath} = !__item.${targetPath};`,
            "}",
          ],
        };
      }
      case "reset_struct_list": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `reset_struct_list on "${field}" requires a struct_list useUiState decl, got "${decl.kind}".`,
          );
        }
        const initVec = this.initialStructListExpr(decl);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return { bodyLines: [`self.${field}.insert(${scopeKey}, ${initVec});`] };
        }
        return { bodyLines: [`self.${field} = ${initVec};`] };
      }
      case "clipboard_write": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::ClipboardWrite(${this.emitEffectArgAsString(op.value, scope)})`,
        };
      }
      case "clipboard_read": {
        this.hasAsyncOps = true;
        const variant = this.ensureClipboardReadVariant(
          assertIdent(op.target_field, "state field"),
        );
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::ClipboardRead(Box::new(${this.messageType}::${variant}))`,
        };
      }
      case "widget_focus": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::Focus(${escapeRustString(op.target_id)}.to_string())`,
        };
      }
      case "widget_focus_next": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: "super::GpuiEffect::FocusNext",
        };
      }
      case "widget_focus_previous": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: "super::GpuiEffect::FocusPrevious",
        };
      }
      case "widget_snap_to_end": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::SnapToEnd(${escapeRustString(op.target_id)}.to_string())`,
        };
      }
      case "plugin_effect": {
        this.hasAsyncOps = true;
        const payloadExpr = this.emitPluginPayloadExpr(op, scope);
        const onResultExpr = op.target_field
          ? `Some(Box::new(${this.messageType}::${this.ensurePluginResultVariant(assertIdent(op.target_field, "state field"))}))`
          : "None";
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::PluginEffect { event: draki_gpui_core::PluginEvent::new(${escapeRustString(op.plugin)}, ${escapeRustString(op.command)}, ${payloadExpr}), on_result: ${onResultExpr} }`,
        };
      }
    }
  }

  public registerActionWithParams(ops: readonly LocalStateOp[]): RegisteredActionInfo {
    const indexVars: string[] = [];
    const indexSlotMap = new Map<string, number>();
    const addIndexVar = (raw: string | undefined): void => {
      if (raw === undefined) return;
      const ident = assertIdent(raw, "loop index");
      if (!indexSlotMap.has(ident)) {
        indexSlotMap.set(ident, indexVars.length);
        indexVars.push(ident);
      }
    };

    const keyExprs: IrExpr[] = [];
    const keySlotMap = new Map<string, number>();
    const keyRefCounts: number[] = [];
    const addKeyExpr = (expr: IrExpr | undefined, refCount = 1): void => {
      if (!expr) return;
      const serialized = JSON.stringify(expr);
      let slot = keySlotMap.get(serialized);
      if (slot === undefined) {
        slot = keyExprs.length;
        keySlotMap.set(serialized, slot);
        keyExprs.push(expr);
        keyRefCounts.push(0);
      }
      keyRefCounts[slot] = (keyRefCounts[slot] ?? 0) + refCount;
    };

    const dynamicArgs: ActionPayloadArg[] = [];

    const declHasKeyScope = (fieldName: string): boolean => {
      const decl = this.declMap.get(assertIdent(fieldName, "state field"));
      return Boolean(decl && "scoped_by_key" in decl && decl.scoped_by_key);
    };

    for (const op of ops) {
      if ("index_var" in op && op.index_var !== undefined) addIndexVar(op.index_var);
      if ("field" in op && "key_expr" in op && op.key_expr && declHasKeyScope(op.field)) {
        addKeyExpr(op.key_expr, op.op === "cycle_string" ? 2 : 1);
      }
      if (op.op === "push_from") {
        if (op.source_index_var !== undefined) addIndexVar(op.source_index_var);
        if (op.source_key_expr && declHasKeyScope(op.source_field)) {
          addKeyExpr(op.source_key_expr, 1);
        }
      }
      if (op.op === "remove_at") {
        if (op.scope_index_var !== undefined) addIndexVar(op.scope_index_var);
        if (op.index_expr) {
          if (op.index_expr.kind === "loop_index") {
            addIndexVar(op.index_expr.var_name);
          } else if (op.index_expr.kind !== "literal_number") {
            dynamicArgs.push({ kind: "usize", expr: op.index_expr });
          }
        }
      }
      if (op.op === "clipboard_write" && op.value.kind === "state") {
        if (op.value.index_var) addIndexVar(op.value.index_var);
        if (op.value.key_expr && declHasKeyScope(op.value.field)) {
          addKeyExpr(op.value.key_expr, 1);
        }
      }
      if (op.op === "plugin_effect") {
        for (const a of op.args) {
          if (a.kind === "state") {
            if (a.index_var) addIndexVar(a.index_var);
            if (a.key_expr && declHasKeyScope(a.field)) {
              addKeyExpr(a.key_expr, 1);
            }
          }
        }
      }
      if (op.op === "set_expr") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        if (decl.kind === "bool" || decl.kind === "int" || decl.kind === "float" || decl.kind === "string") {
          dynamicArgs.push({ kind: decl.kind, expr: op.expr });
        } else {
          throw new StaticEvalError(
            `Dynamic setter on "${op.field}" (${decl.kind}) is not supported.`,
          );
        }
      }
      if (op.op === "set_struct") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        if (decl.kind !== "struct") {
          throw new StaticEvalError(
            `set_struct on "${op.field}" requires a struct useUiState decl, got "${decl.kind}".`,
          );
        }
        const rootField: LocalStructField = {
          name: decl.id,
          rust_name: decl.id,
          kind: "struct",
          struct_name: decl.struct_name,
          struct_fields: decl.fields,
        };
        collectStructFieldDynamicArgs(
          op.value,
          rootField,
          dynamicArgs,
          `set_struct on "${op.field}"`,
        );
      }
      if (op.op === "set_struct_field") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        if (decl.kind !== "struct") {
          throw new StaticEvalError(
            `set_struct_field on "${op.field}" requires a struct useUiState decl, got "${decl.kind}".`,
          );
        }
        const { fieldMeta, targetPath } = resolveStructPathInFields(
          decl.fields,
          op.field,
          op.struct_field,
          op.field_path,
        );
        collectStructFieldDynamicArgs(
          op.value,
          fieldMeta,
          dynamicArgs,
          `set_struct_field("${targetPath}") on "${op.field}"`,
        );
      }
      if (op.op === "push_struct") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `push_struct on "${op.field}" requires a struct_list useUiState decl, got "${decl.kind}".`,
          );
        }
        for (const f of decl.fields) {
          const rawExpr = lookupFieldExprInRecord(
            op.fields,
            f,
            `push_struct on "${op.field}"`,
          );
          collectStructFieldDynamicArgs(
            rawExpr,
            f,
            dynamicArgs,
            `push_struct on "${op.field}"`,
          );
        }
      }
      if (op.op === "update_struct_at") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        if (decl.kind !== "struct_list") {
          throw new StaticEvalError(
            `update_struct_at on "${op.field}" requires a struct_list useUiState decl, got "${decl.kind}".`,
          );
        }
        if (op.index.kind === "loop_index") {
          addIndexVar(op.index.var_name);
        } else if (op.index.kind !== "literal_number") {
          dynamicArgs.push({ kind: "usize", expr: op.index });
        }
        for (const f of decl.fields) {
          const rawExpr = Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
            ? op.fields[f.rust_name]
            : op.fields[f.name];
          if (!rawExpr) continue;
          collectStructFieldDynamicArgs(
            rawExpr,
            f,
            dynamicArgs,
            `update_struct_at on "${op.field}"`,
          );
        }
        for (const nf of op.nested_fields ?? []) {
          const { fieldMeta, targetPath } = resolveStructPathInFields(
            decl.fields,
            op.field,
            nf.struct_field,
            nf.field_path,
          );
          collectStructFieldDynamicArgs(
            nf.value,
            fieldMeta,
            dynamicArgs,
            `update_struct_at("${targetPath}") on "${op.field}"`,
          );
        }
      }
      if (op.op === "toggle_struct_at") {
        if (op.index.kind === "loop_index") {
          addIndexVar(op.index.var_name);
        } else if (op.index.kind !== "literal_number") {
          dynamicArgs.push({ kind: "usize", expr: op.index });
        }
      }
    }

    const normIdx = (v: string | undefined) =>
      v === undefined ? undefined : `#idx${indexSlotMap.get(v)}`;
    const normKey = (e: IrExpr | undefined) =>
      e === undefined ? undefined : `#key${keySlotMap.get(JSON.stringify(e))}`;
    const normIndexExpr = (e: IrExpr) => {
      if (e.kind === "literal_number") return { lit: Math.max(0, Math.trunc(e.value)) };
      if (e.kind === "loop_index") return { idx: normIdx(e.var_name) };
      return { dyn: "usize" };
    };
    const normEffectArg = (a: EffectArgExpr) =>
      a.kind === "state"
        ? {
            ...a,
            ...(a.index_var ? { index_var: normIdx(a.index_var) } : {}),
            ...(a.key_expr ? { key_expr: normKey(a.key_expr) } : {}),
          }
        : a;

    const normalizedOps = ops.map((op) => {
      const commonScope = {
        ...("index_var" in op && op.index_var ? { index_var: normIdx(op.index_var) } : {}),
        ...("key_expr" in op && op.key_expr ? { key_expr: normKey(op.key_expr) } : {}),
      };
      if (op.op === "set_expr") {
        return { op: op.op, field: op.field, value_kind: op.value_kind, ...commonScope };
      }
      if (op.op === "push_from") {
        return {
          ...op,
          ...commonScope,
          ...(op.source_index_var ? { source_index_var: normIdx(op.source_index_var) } : {}),
          ...(op.source_key_expr ? { source_key_expr: normKey(op.source_key_expr) } : {}),
        };
      }
      if (op.op === "remove_at") {
        return {
          ...op,
          ...commonScope,
          ...(op.scope_index_var ? { scope_index_var: normIdx(op.scope_index_var) } : {}),
          ...(op.index_expr ? { index_expr: normIndexExpr(op.index_expr) } : {}),
        };
      }
      if (op.op === "set_struct") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        const normVal =
          decl.kind === "struct"
            ? normalizeStructFieldExpr(
                op.value,
                {
                  name: decl.id,
                  rust_name: decl.id,
                  kind: "struct",
                  struct_name: decl.struct_name,
                  struct_fields: decl.fields,
                },
                `set_struct on "${op.field}"`,
              )
            : { dyn: "struct" };
        return { op: op.op, field: op.field, value: normVal, ...commonScope };
      }
      if (op.op === "set_struct_field") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        let normVal: unknown = { dyn: op.value_kind };
        if (decl.kind === "struct") {
          const { fieldMeta, targetPath } = resolveStructPathInFields(
            decl.fields,
            op.field,
            op.struct_field,
            op.field_path,
          );
          normVal = normalizeStructFieldExpr(
            op.value,
            fieldMeta,
            `set_struct_field("${targetPath}") on "${op.field}"`,
          );
        }
        return {
          op: op.op,
          field: op.field,
          struct_field: op.struct_field,
          ...(op.field_path ? { field_path: op.field_path } : {}),
          value_kind: op.value_kind,
          value: normVal,
          ...commonScope,
        };
      }
      if (op.op === "push_struct") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        const normFields: Record<string, unknown> = {};
        if (decl.kind === "struct_list") {
          for (const f of decl.fields) {
            const rawExpr = lookupFieldExprInRecord(
              op.fields,
              f,
              `push_struct on "${op.field}"`,
            );
            normFields[f.rust_name] = normalizeStructFieldExpr(
              rawExpr,
              f,
              `push_struct on "${op.field}"`,
            );
          }
        }
        return { op: op.op, field: op.field, fields: normFields, ...commonScope };
      }
      if (op.op === "update_struct_at") {
        const decl = this.getDecl(assertIdent(op.field, "state field"));
        const normFields: Record<string, unknown> = {};
        const normNested: Array<Record<string, unknown>> = [];
        if (decl.kind === "struct_list") {
          for (const f of decl.fields) {
            const rawExpr = Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
              ? op.fields[f.rust_name]
              : op.fields[f.name];
            if (!rawExpr) continue;
            normFields[f.rust_name] = normalizeStructFieldExpr(
              rawExpr,
              f,
              `update_struct_at on "${op.field}"`,
            );
          }
          for (const nf of op.nested_fields ?? []) {
            const { fieldMeta, targetPath } = resolveStructPathInFields(
              decl.fields,
              op.field,
              nf.struct_field,
              nf.field_path,
            );
            normNested.push({
              field_path: nf.field_path,
              struct_field: nf.struct_field,
              value_kind: nf.value_kind,
              value: normalizeStructFieldExpr(
                nf.value,
                fieldMeta,
                `update_struct_at("${targetPath}") on "${op.field}"`,
              ),
            });
          }
        }
        return {
          op: op.op,
          field: op.field,
          index: normIndexExpr(op.index),
          fields: normFields,
          ...(normNested.length > 0 ? { nested_fields: normNested } : {}),
          ...commonScope,
        };
      }
      if (op.op === "toggle_struct_at") {
        return {
          op: op.op,
          field: op.field,
          index: normIndexExpr(op.index),
          struct_field: op.struct_field,
          ...(op.field_path ? { field_path: op.field_path } : {}),
          ...commonScope,
        };
      }
      if (op.op === "clipboard_write") {
        return { ...op, value: normEffectArg(op.value) };
      }
      if (op.op === "plugin_effect") {
        return { ...op, args: op.args.map(normEffectArg) };
      }
      return { ...op, ...commonScope };
    });

    const key = `action:${JSON.stringify(normalizedOps)}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) {
      return { variantName: existing, indexVars, keyExprs, dynamicArgs };
    }

    const payloadTypes: string[] = [
      ...indexVars.map(() => "usize"),
      ...keyExprs.map(() => "String"),
      ...dynamicArgs.map((da) => rustTypeForActionPayloadArg(da)),
    ];

    const totalParams = payloadTypes.length;
    const paramNameForSlot = (slot: number) => (totalParams === 1 ? "v" : `v${slot}`);
    const remainingKeyRefs = [...keyRefCounts];
    const scope: ScopeAccess = {
      idxParamOf: (idxVar: string): string => {
        const slot = indexSlotMap.get(idxVar);
        if (slot === undefined) {
          throw new StaticEvalError(`Missing loop index slot for "${idxVar}".`);
        }
        return paramNameForSlot(slot);
      },
      keyParamRef: (keyExpr: IrExpr): string => {
        const slot = keySlotMap.get(JSON.stringify(keyExpr));
        if (slot === undefined) {
          throw new StaticEvalError(`Missing scope key slot for keyed op.`);
        }
        remainingKeyRefs[slot] = Math.max(0, (remainingKeyRefs[slot] ?? 0) - 1);
        return paramNameForSlot(indexVars.length + slot);
      },
      keyParamOwned: (keyExpr: IrExpr): string => {
        const slot = keySlotMap.get(JSON.stringify(keyExpr));
        if (slot === undefined) {
          throw new StaticEvalError(`Missing scope key slot for keyed op.`);
        }
        remainingKeyRefs[slot] = Math.max(0, (remainingKeyRefs[slot] ?? 0) - 1);
        const param = paramNameForSlot(indexVars.length + slot);
        return remainingKeyRefs[slot]! > 0 ? `${param}.clone()` : param;
      },
    };
    let dynamicCursor = 0;
    const nextDynamicParam = (): string =>
      paramNameForSlot(indexVars.length + keyExprs.length + dynamicCursor++);

    const variantName = this.allocateVariantName(
      preferredActionVariantName(ops, this.variants.length),
    );
    const bodyLines: string[] = [];
    const effectExprs: string[] = [];
    for (const op of ops) {
      const emitted = this.emitSingleOp(op, scope, nextDynamicParam);
      bodyLines.push(...emitted.bodyLines);
      if (emitted.effectExpr) effectExprs.push(emitted.effectExpr);
    }
    this.variants.push({
      variantName,
      ...(totalParams === 1
        ? { payloadType: payloadTypes[0] }
        : totalParams > 1
          ? { payloadTypes }
          : {}),
      bodyLines,
      effectExprs,
    });
    this.dedupKeyToVariant.set(key, variantName);
    return { variantName, indexVars, keyExprs, dynamicArgs };
  }

  public registerAction(ops: readonly LocalStateOp[]): string {
    return this.registerActionWithParams(ops).variantName;
  }

  public registerSetter(
    field: string,
    formatTemplate?: string,
    scoped: boolean | "index" | "key" = false,
  ): string {
    const fieldIdent = assertIdent(field, "state field");
    const hasTemplate = formatTemplate !== undefined;
    const decl = this.getDecl(fieldIdent);
    const isKeyScoped = Boolean(
      scoped === "key" && "scoped_by_key" in decl && decl.scoped_by_key,
    );
    const isIndexScoped = Boolean(
      (scoped === true || scoped === "index") &&
        "scoped_by_index" in decl &&
        decl.scoped_by_index,
    );
    const isScoped = isKeyScoped || isIndexScoped;
    const scopeKeyType = isKeyScoped ? "String" : "usize";
    const scopeTag = isKeyScoped ? ":keyed" : isIndexScoped ? ":scoped" : "";
    const key = hasTemplate
      ? `setter:${fieldIdent}${scopeTag}:fmt:${formatTemplate}`
      : `setter:${fieldIdent}${scopeTag}:raw`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const valVar = isScoped ? "v1" : "v";
    let valueType: string;
    let bodyLines: string[];

    if (decl.kind === "bool") {
      valueType = "bool";
      bodyLines = isScoped
        ? [`self.${fieldIdent}.insert(v0, ${valVar});`]
        : [`self.${fieldIdent} = ${valVar};`];
    } else if (decl.kind === "float") {
      valueType = "f32";
      bodyLines = isScoped
        ? [`self.${fieldIdent}.insert(v0, ${valVar});`]
        : [`self.${fieldIdent} = ${valVar};`];
    } else if (decl.kind === "int") {
      valueType = "i32";
      bodyLines = isScoped
        ? [`self.${fieldIdent}.insert(v0, ${valVar});`]
        : [`self.${fieldIdent} = ${valVar};`];
    } else if (decl.kind === "string") {
      valueType = "String";
      if (hasTemplate) {
        if (formatTemplate.includes("{}")) {
          const fmtExpr = `format!(${escapeRustString(formatSetterTemplate(formatTemplate, valVar))})`;
          bodyLines = isScoped
            ? [`self.${fieldIdent}.insert(v0, ${fmtExpr});`]
            : [`self.${fieldIdent} = ${fmtExpr};`];
        } else {
          bodyLines = isScoped
            ? [
                `let _ = ${valVar};`,
                `self.${fieldIdent}.insert(v0, ${escapeRustString(formatTemplate)}.to_string());`,
              ]
            : [
                `let _ = ${valVar};`,
                `self.${fieldIdent} = ${escapeRustString(formatTemplate)}.to_string();`,
              ];
        }
      } else {
        bodyLines = isScoped
          ? [`self.${fieldIdent}.insert(v0, ${valVar});`]
          : [`self.${fieldIdent} = ${valVar};`];
      }
    } else if (decl.kind === "text_editor") {
      valueType = "String";
      bodyLines = [`self.${fieldIdent}.set_text(${valVar});`];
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
      ...(isScoped ? { payloadTypes: [scopeKeyType, valueType] } : { payloadType: valueType }),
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
      `self.${fieldIdent}.set_text(v);`,
      ...(syncMdIdent
        ? [`self.${syncMdIdent} = self.${fieldIdent}.text().to_string();`]
        : []),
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

export function emitGpuiEffectRuntime(): string[] {
  return [
    "#[allow(dead_code)]",
    "pub enum GpuiEffect<M> {",
    "    None,",
    "    ClipboardWrite(String),",
    "    ClipboardRead(Box<dyn FnOnce(Option<String>) -> M>),",
    "    Focus(String),",
    "    FocusNext,",
    "    FocusPrevious,",
    "    SnapToEnd(String),",
    "    PluginEffect {",
    "        event: draki_gpui_core::PluginEvent,",
    "        on_result: Option<Box<dyn FnOnce(Option<String>) -> M>>,",
    "    },",
    "    Spawn(std::pin::Pin<Box<dyn std::future::Future<Output = M> + 'static>>),",
    "    Batch(Vec<GpuiEffect<M>>),",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl<M: 'static> GpuiEffect<M> {",
    "    pub fn map<U: 'static>(self, f: fn(M) -> U) -> GpuiEffect<U> {",
    "        match self {",
    "            Self::None => GpuiEffect::None,",
    "            Self::ClipboardWrite(text) => GpuiEffect::ClipboardWrite(text),",
    "            Self::ClipboardRead(cb) => GpuiEffect::ClipboardRead(Box::new(move |v| f(cb(v)))),",
    "            Self::Focus(id) => GpuiEffect::Focus(id),",
    "            Self::FocusNext => GpuiEffect::FocusNext,",
    "            Self::FocusPrevious => GpuiEffect::FocusPrevious,",
    "            Self::SnapToEnd(id) => GpuiEffect::SnapToEnd(id),",
    "            Self::PluginEffect { event, on_result } => GpuiEffect::PluginEffect {",
    "                event,",
    "                on_result: on_result.map(|cb| -> Box<dyn FnOnce(Option<String>) -> U> {",
    "                    Box::new(move |v| f(cb(v)))",
    "                }),",
    "            },",
    "            Self::Spawn(fut) => GpuiEffect::Spawn(Box::pin(async move { f(fut.await) })),",
    "            Self::Batch(items) => GpuiEffect::Batch(items.into_iter().map(|e| e.map(f)).collect()),",
    "        }",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "trait IntoGpuiEffect<M: 'static> {",
    "    fn into_gpui_effect(self, wrap: fn(M) -> AppMessage) -> GpuiEffect<AppMessage>;",
    "}",
    "",
    "impl<M: 'static> IntoGpuiEffect<M> for () {",
    "    fn into_gpui_effect(self, _wrap: fn(M) -> AppMessage) -> GpuiEffect<AppMessage> {",
    "        GpuiEffect::None",
    "    }",
    "}",
    "",
    "impl<M: 'static> IntoGpuiEffect<M> for GpuiEffect<M> {",
    "    fn into_gpui_effect(self, wrap: fn(M) -> AppMessage) -> GpuiEffect<AppMessage> {",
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
  const structDefs: string[] = [];
  const emittedStructNames = new Set<string>();
  const fields: string[] = [];
  const defaults: string[] = [];

  const emitStructDefRecursive = (
    structName: string,
    structFields: readonly LocalStructField[],
  ): void => {
    const structIdent = assertIdent(structName, "struct name");
    if (emittedStructNames.has(structIdent)) return;
    // Depth-first: emit nested child structs before their enclosing parent struct.
    for (const f of structFields) {
      if ((f.kind === "struct" || f.kind === "struct_list") && f.struct_name && f.struct_fields) {
        emitStructDefRecursive(f.struct_name, f.struct_fields);
      }
    }
    emittedStructNames.add(structIdent);
    structDefs.push(
      "    #[derive(Debug, Clone, PartialEq)]",
      `    pub struct ${structIdent} {`,
      ...structFields.map((f) => {
        const fIdent = assertIdent(f.rust_name, "struct field");
        return `        pub ${fIdent}: ${emitStructFieldRustType(f)},`;
      }),
      "    }",
      "",
    );
  };

  for (const decl of collector.decls) {
    if (decl.kind === "struct" || decl.kind === "struct_list") {
      emitStructDefRecursive(decl.struct_name, decl.fields);
    }

    const field = assertIdent(decl.id, "state field");
    const isKeyScoped = "scoped_by_key" in decl && Boolean(decl.scoped_by_key);
    const isIdxScoped = "scoped_by_index" in decl && Boolean(decl.scoped_by_index);
    const scopeKeyType = isKeyScoped ? "String" : isIdxScoped ? "usize" : null;
    switch (decl.kind) {
      case "bool":
        if (scopeKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopeKeyType}, bool>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: bool,`);
          defaults.push(`            ${field}: ${decl.initial},`);
        }
        break;
      case "int":
        if (scopeKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopeKeyType}, i32>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: i32,`);
          defaults.push(`            ${field}: ${Math.round(decl.initial)},`);
        }
        break;
      case "float":
        if (scopeKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopeKeyType}, f32>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: f32,`);
          defaults.push(`            ${field}: ${formatFloat(decl.initial)},`);
        }
        break;
      case "string":
        if (scopeKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopeKeyType}, String>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: String,`);
          defaults.push(`            ${field}: ${escapeRustString(decl.initial)}.to_string(),`);
        }
        break;
      case "string_list": {
        if (scopeKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopeKeyType}, Vec<String>>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: Vec<String>,`);
          const items = decl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
          defaults.push(`            ${field}: vec![${items}],`);
        }
        break;
      }
      case "struct": {
        const structIdent = assertIdent(decl.struct_name, "struct name");
        if (scopeKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopeKeyType}, ${structIdent}>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: ${structIdent},`);
          defaults.push(
            `            ${field}: ${emitStructLiteralExpr(decl.struct_name, decl.fields, decl.initial)},`,
          );
        }
        break;
      }
      case "struct_list": {
        const structIdent = assertIdent(decl.struct_name, "struct name");
        if (scopeKeyType) {
          fields.push(
            `    pub ${field}: std::collections::HashMap<${scopeKeyType}, Vec<${structIdent}>>,`,
          );
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: Vec<${structIdent}>,`);
          defaults.push(
            `            ${field}: ${emitStructListLiteralExpr(decl.struct_name, decl.fields, decl.initial)},`,
          );
        }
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
        fields.push(`    pub ${field}: draki_gpui_core::TextBuffer,`);
        defaults.push(
          `            ${field}: draki_gpui_core::TextBuffer::with_text(${escapeRustString(decl.initial)}),`,
        );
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
        v.payloadTypes && v.payloadTypes.length > 0
          ? `        ${v.variantName}(${v.payloadTypes.join(", ")}),`
          : v.payloadType
            ? `        ${v.variantName}(${v.payloadType}),`
            : `        ${v.variantName},`,
      ),
      "    }",
    );

    const arms: string[] = [];
    for (const v of collector.variants) {
      const pat =
        v.payloadTypes && v.payloadTypes.length > 0
          ? `${messageIdent}::${v.variantName}(${v.payloadTypes.map((_, i) => `v${i}`).join(", ")})`
          : v.payloadType
            ? `${messageIdent}::${v.variantName}(v)`
            : `${messageIdent}::${v.variantName}`;
      if (collector.hasAsyncOps) {
        const retExpr =
          v.effectExprs.length === 0
            ? "super::GpuiEffect::None"
            : v.effectExprs.length === 1
              ? v.effectExprs[0]!
              : `super::GpuiEffect::Batch(vec![${v.effectExprs.join(", ")}])`;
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
      ? `        pub fn update(${updateArgs.join(", ")}) -> super::GpuiEffect<${messageIdent}> {`
      : `        pub fn update(${updateArgs.join(", ")}) {`;
    implMethods.push(updateSig, "            match msg {", ...arms, "            }", "        }");
  }

  const canDeriveDefault = collector.decls.every((decl) => {
    if ("scoped_by_index" in decl && decl.scoped_by_index) return true;
    if ("scoped_by_key" in decl && decl.scoped_by_key) return true;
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
      case "struct_list":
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
    ...structDefs,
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
