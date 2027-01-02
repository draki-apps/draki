import {
  emitI18nJsonValueExpr,
  emitPluginPayloadExpr as emitSharedPluginPayload,
  escapeFormatLiteral,
  sanitizeVariantSeed,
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

function formatSetterTemplate(template: string, varName = "v"): string {
  return template
    .split("{}")
    .map((part) => escapeFormatLiteral(part))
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
      case "widget_blur": return "Blur";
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

  private emitEffectArgForFormat(arg: EffectArgExpr, scope?: ScopeAccess): string {
    const raw = this.emitEffectArgAsString(arg, scope);
    if (raw.endsWith(".to_string()")) {
      return raw.slice(0, -".to_string()".length);
    }
    if (raw.endsWith(".clone()")) {
      return `&${raw.slice(0, -".clone()".length)}`;
    }
    return raw;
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

  private emitPluginPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    scope?: ScopeAccess,
  ): string {
    const strRef = (arg: EffectArgExpr) => this.emitEffectArgAsStrRef(arg, scope);
    const readNumeric = (
      arg: Extract<EffectArgExpr, { kind: "state" }>,
      kind: "bool" | "int" | "float",
    ): string | undefined => {
      const field = assertIdent(arg.field, "state field");
      const decl = this.getDecl(field);
      const scopeRef = this.resolveEffectArgScopeRef(decl, arg, scope);
      if (decl.kind === "bool" && kind === "bool") {
        return scopeRef !== undefined
          ? `self.${field}.get(&${scopeRef}).copied().unwrap_or(${decl.initial})`
          : `self.${field}`;
      }
      if (decl.kind === "int" && kind === "int") {
        return scopeRef !== undefined
          ? `self.${field}.get(&${scopeRef}).copied().unwrap_or(${Math.round(decl.initial)})`
          : `self.${field}`;
      }
      if (decl.kind === "float" && kind === "float") {
        if (scopeRef !== undefined) {
          const val = `self.${field}.get(&${scopeRef}).copied().unwrap_or(${formatFloat(decl.initial)})`;
          return `{ let __v = ${val}; if __v.is_finite() { __v.to_string() } else { super::__draki_json_string(&__v.to_string()) } }`;
        }
        return `if self.${field}.is_finite() { self.${field}.to_string() } else { super::__draki_json_string(&self.${field}.to_string()) }`;
      }
      return undefined;
    };
    return emitSharedPluginPayload(op, {
      strRef,
      valueExpr: (arg) => this.emitEffectArgExpr(arg, scope),
      asString: (arg) => this.emitEffectArgAsString(arg, scope),
      formatArg: (arg) => this.emitEffectArgForFormat(arg, scope),
      jsonValue: (arg, hint) =>
        emitI18nJsonValueExpr(arg, hint, {
          strRef,
          readBoolState: (stateArg) => readNumeric(stateArg, "bool"),
          readIntState: (stateArg) => readNumeric(stateArg, "int"),
          readFloatState: (stateArg) => readNumeric(stateArg, "float"),
        }),
    });
  }

  private ensureClipboardReadVariant(targetField: string): string {
    const existing = this.clipReadVariantByField.get(targetField);
    if (existing) return existing;

    const decl = this.getDecl(targetField);
    const variantName = this.allocateVariantName(`Clipboard_${targetField}`);
    if ("scoped_by_key" in decl && decl.scoped_by_key) {
      this.variants.push({
        variantName,
        payloadTypes: ["String", "Option<String>"],
        bodyLines: [
          `if let Some(text) = v1 && self.${targetField}.get(&v0) != Some(&text) {`,
          `    self.${targetField}.insert(v0, text);`,
          "    __mark_dirty();",
          "}",
        ],
        effectExprs: [],
      });
    } else if ("scoped_by_index" in decl && decl.scoped_by_index) {
      this.variants.push({
        variantName,
        payloadTypes: ["usize", "Option<String>"],
        bodyLines: [
          `if let Some(text) = v1 && self.${targetField}.get(&v0) != Some(&text) {`,
          `    self.${targetField}.insert(v0, text);`,
          "    __mark_dirty();",
          "}",
        ],
        effectExprs: [],
      });
    } else {
      this.variants.push({
        variantName,
        payloadType: "Option<String>",
        bodyLines: [
          `if let Some(text) = v && self.${targetField} != text {`,
          `    self.${targetField} = text;`,
          "    __mark_dirty();",
          "}",
        ],
        effectExprs: [],
      });
    }
    this.clipReadVariantByField.set(targetField, variantName);
    return variantName;
  }

  private ensurePluginResultVariant(targetField: string): string {
    const existing = this.pluginResultVariantByField.get(targetField);
    if (existing) return existing;

    const decl = this.getDecl(targetField);
    const variantName = this.allocateVariantName(`Plugin_result_${targetField}`);
    if ("scoped_by_key" in decl && decl.scoped_by_key) {
      this.variants.push({
        variantName,
        payloadTypes: ["String", "Option<String>"],
        bodyLines: [
          `if let Some(value) = v1 && self.${targetField}.get(&v0) != Some(&value) {`,
          `    self.${targetField}.insert(v0, value);`,
          "    __mark_dirty();",
          "}",
        ],
        effectExprs: [],
      });
    } else if ("scoped_by_index" in decl && decl.scoped_by_index) {
      this.variants.push({
        variantName,
        payloadTypes: ["usize", "Option<String>"],
        bodyLines: [
          `if let Some(value) = v1 && self.${targetField}.get(&v0) != Some(&value) {`,
          `    self.${targetField}.insert(v0, value);`,
          "    __mark_dirty();",
          "}",
        ],
        effectExprs: [],
      });
    } else {
      this.variants.push({
        variantName,
        payloadType: "Option<String>",
        bodyLines: [
          `if let Some(value) = v && self.${targetField} != value {`,
          `    self.${targetField} = value;`,
          "    __mark_dirty();",
          "}",
        ],
        effectExprs: [],
      });
    }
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
          return {
            bodyLines: [
              `{ let __k = ${scopeKey}; if self.${field}.get(&__k) != Some(&${op.value}) { self.${field}.insert(__k, ${op.value}); __mark_dirty(); } }`,
            ],
          };
        }
        const cond = op.value ? `!self.${field}` : `self.${field}`;
        return {
          bodyLines: [`if ${cond} { self.${field} = ${op.value}; __mark_dirty(); }`],
        };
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
              "__mark_dirty();",
            ],
          };
        }
        return { bodyLines: [`self.${field} = !self.${field};`, "__mark_dirty();"] };
      }
      case "set_number": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}`;
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [
              `{ let __k = ${scopeKey}; if self.${field}.get(&__k) != Some(&${lit}) { self.${field}.insert(__k, ${lit}); __mark_dirty(); } }`,
            ],
          };
        }
        return {
          bodyLines: [`if self.${field} != ${lit} { self.${field} = ${lit}; __mark_dirty(); }`],
        };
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
              "__mark_dirty();",
            ],
          };
        }
        return { bodyLines: [`self.${field} += ${lit};`, "__mark_dirty();"] };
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
              "__mark_dirty();",
            ],
          };
        }
        return { bodyLines: [`self.${field} -= ${lit};`, "__mark_dirty();"] };
      }
      case "set_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        const strLit = escapeRustString(op.value);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [
              `{ let __k = ${scopeKey}; if self.${field}.get(&__k).map(String::as_str) != Some(${strLit}) { self.${field}.insert(__k, ${strLit}.to_string()); __mark_dirty(); } }`,
            ],
          };
        }
        return {
          bodyLines: [
            `if self.${field} != ${strLit} { self.${field} = ${strLit}.to_string(); __mark_dirty(); }`,
          ],
        };
      }
      case "clear_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [
              `{ let __k = ${scopeKey}; if self.${field}.get(&__k).is_none_or(|s| !s.is_empty()) { self.${field}.insert(__k, String::new()); __mark_dirty(); } }`,
            ],
          };
        }
        return {
          bodyLines: [`if !self.${field}.is_empty() { self.${field}.clear(); __mark_dirty(); }`],
        };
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
              "__mark_dirty();",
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
              "__mark_dirty();",
            ],
          };
        }
        return {
          bodyLines: [
            `let options: &[&str] = &[${list}];`,
            `let next_idx = options.iter().position(|&s| s == self.${field}.as_str()).map_or(0, |i| (i + 1) % options.len());`,
            `self.${field} = options[next_idx].to_string();`,
            "__mark_dirty();",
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
              "__mark_dirty();",
            ],
          };
        }
        return {
          bodyLines: [
            `self.${field}.push(${escapeRustString(op.value)}.to_string());`,
            "__mark_dirty();",
          ],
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
              lines.push("    __mark_dirty();");
              lines.push("}");
            } else {
              lines.push(`self.${field}.push(trimmed.to_string());`);
              lines.push("__mark_dirty();");
            }
          } else {
            lines.push(`self.${field}.push(self.${sourceField}.clone());`);
            lines.push("__mark_dirty();");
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
            lines.push("    __mark_dirty();");
            lines.push("}");
          } else {
            lines.push(pushExpr("trimmed.to_string()"));
            lines.push("__mark_dirty();");
          }
        } else {
          lines.push(pushExpr("__src"));
          lines.push("__mark_dirty();");
        }
        return { bodyLines: lines };
      }
      case "clear_list": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [
              `{ let __k = ${scopeKey}; if self.${field}.get(&__k).is_none_or(|v| !v.is_empty()) { self.${field}.insert(__k, Vec::new()); __mark_dirty(); } }`,
            ],
          };
        }
        return {
          bodyLines: [`if !self.${field}.is_empty() { self.${field}.clear(); __mark_dirty(); }`],
        };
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
                "    __mark_dirty();",
                "}",
              ],
            };
          }
        }
        return {
          bodyLines: [
            `if ${guardCond(`self.${field}`)} {`,
            `    self.${field}.remove(${removeIdx});`,
            "    __mark_dirty();",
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
            bodyLines: [
              `{ let __k = ${scopeKey}; if self.${field}.get(&__k) != Some(&${valParam}) { self.${field}.insert(__k, ${valParam}); __mark_dirty(); } }`,
            ],
          };
        }
        return {
          bodyLines: [`if self.${field} != ${valParam} { self.${field} = ${valParam}; __mark_dirty(); }`],
        };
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
        let usedDynParam = false;
        const valExpr = emitStructFieldValueExpr(
          op.value,
          rootField,
          () => {
            usedDynParam = true;
            return nextDynamicParam();
          },
          `set_struct on "${field}"`,
        );
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          return {
            bodyLines: [
              `{ let __k = ${scopeKey}; let __next = ${valExpr}; if self.${field}.get(&__k) != Some(&__next) { self.${field}.insert(__k, __next); __mark_dirty(); } }`,
            ],
          };
        }
        if (/^[A-Za-z_][A-Za-z0-9_]*$/.test(valExpr)) {
          return {
            bodyLines: [`if self.${field} != ${valExpr} { self.${field} = ${valExpr}; __mark_dirty(); }`],
          };
        }
        if (!usedDynParam) {
          return {
            bodyLines: [
              `if self.${field} != (${valExpr}) { self.${field} = ${valExpr}; __mark_dirty(); }`,
            ],
          };
        }
        return {
          bodyLines: [
            `{ let __next = ${valExpr}; if self.${field} != __next { self.${field} = __next; __mark_dirty(); } }`,
          ],
        };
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
        let usedDynParam = false;
        const valExpr = emitStructFieldValueExpr(
          op.value,
          fieldMeta,
          () => {
            usedDynParam = true;
            return nextDynamicParam();
          },
          `set_struct_field("${targetPath}") on "${field}"`,
        );
        const scopeKey = this.resolveOpOwnedScope(decl, op.index_var, op.key_expr, scope);
        if (scopeKey !== undefined) {
          const initExpr = this.initialStructExpr(decl);
          if (fieldMeta.kind === "bool" && op.value.kind === "literal_bool") {
            const cond = op.value.value ? `!__entry.${targetPath}` : `__entry.${targetPath}`;
            return {
              bodyLines: [
                `{ let __entry = self.${field}.entry(${scopeKey}).or_insert_with(|| ${initExpr}); if ${cond} { __entry.${targetPath} = ${op.value.value}; __mark_dirty(); } }`,
              ],
            };
          }
          if (fieldMeta.kind === "string" && op.value.kind === "literal_string") {
            return {
              bodyLines: [
                `{ let __entry = self.${field}.entry(${scopeKey}).or_insert_with(|| ${initExpr}); if __entry.${targetPath} != ${escapeRustString(op.value.value)} { __entry.${targetPath} = ${valExpr}; __mark_dirty(); } }`,
              ],
            };
          }
          return {
            bodyLines: [
              `{ let __entry = self.${field}.entry(${scopeKey}).or_insert_with(|| ${initExpr}); let __next = ${valExpr}; if __entry.${targetPath} != __next { __entry.${targetPath} = __next; __mark_dirty(); } }`,
            ],
          };
        }
        if (fieldMeta.kind === "bool" && op.value.kind === "literal_bool") {
          const cond = op.value.value
            ? `!self.${field}.${targetPath}`
            : `self.${field}.${targetPath}`;
          return {
            bodyLines: [
              `if ${cond} { self.${field}.${targetPath} = ${op.value.value}; __mark_dirty(); }`,
            ],
          };
        }
        if (fieldMeta.kind === "string" && op.value.kind === "literal_string") {
          return {
            bodyLines: [
              `if self.${field}.${targetPath} != ${escapeRustString(op.value.value)} { self.${field}.${targetPath} = ${valExpr}; __mark_dirty(); }`,
            ],
          };
        }
        if (fieldMeta.kind === "string_list" && op.value.kind === "literal_string_list") {
          if (op.value.values.length === 0) {
            return {
              bodyLines: [
                `if !self.${field}.${targetPath}.is_empty() { self.${field}.${targetPath} = ${valExpr}; __mark_dirty(); }`,
              ],
            };
          }
          const sliceLit = `[${op.value.values.map(escapeRustString).join(", ")}]`;
          return {
            bodyLines: [
              `if self.${field}.${targetPath}.as_slice() != ${sliceLit} { self.${field}.${targetPath} = ${valExpr}; __mark_dirty(); }`,
            ],
          };
        }
        if (/^[A-Za-z_][A-Za-z0-9_]*$/.test(valExpr) || (!usedDynParam && (fieldMeta.kind === "bool" || fieldMeta.kind === "int" || fieldMeta.kind === "float"))) {
          return {
            bodyLines: [
              `if self.${field}.${targetPath} != ${valExpr} { self.${field}.${targetPath} = ${valExpr}; __mark_dirty(); }`,
            ],
          };
        }
        if (!usedDynParam) {
          return {
            bodyLines: [
              `if self.${field}.${targetPath} != (${valExpr}) { self.${field}.${targetPath} = ${valExpr}; __mark_dirty(); }`,
            ],
          };
        }
        return {
          bodyLines: [
            `{ let __next = ${valExpr}; if self.${field}.${targetPath} != __next { self.${field}.${targetPath} = __next; __mark_dirty(); } }`,
          ],
        };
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
              "__mark_dirty();",
            ],
          };
        }
        return {
          bodyLines: [
            `self.${field}.${targetPath} = !self.${field}.${targetPath};`,
            "__mark_dirty();",
          ],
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
          return {
            bodyLines: [
              `{ let __k = ${scopeKey}; let __next = ${initExpr}; if self.${field}.get(&__k) != Some(&__next) { self.${field}.insert(__k, __next); __mark_dirty(); } }`,
            ],
          };
        }
        return {
          bodyLines: [
            `if self.${field} != (${initExpr}) { self.${field} = ${initExpr}; __mark_dirty(); }`,
          ],
        };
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
              "__mark_dirty();",
            ],
          };
        }
        return { bodyLines: [`self.${field}.push(${structExpr});`, "__mark_dirty();"] };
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
              "    __mark_dirty();",
              "}",
            ],
          };
        }
        return {
          bodyLines: [
            `if let Some(__item) = self.${field}.get_mut(${idxExpr}) {`,
            ...assignLines,
            "    __mark_dirty();",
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
              "    __mark_dirty();",
              "}",
            ],
          };
        }
        return {
          bodyLines: [
            `if let Some(__item) = self.${field}.get_mut(${idxExpr}) {`,
            `    __item.${targetPath} = !__item.${targetPath};`,
            "    __mark_dirty();",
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
          return {
            bodyLines: [
              `{ let __k = ${scopeKey}; let __next = ${initVec}; if self.${field}.get(&__k) != Some(&__next) { self.${field}.insert(__k, __next); __mark_dirty(); } }`,
            ],
          };
        }
        return {
          bodyLines: [
            `{ let __next = ${initVec}; if self.${field} != __next { self.${field} = __next; __mark_dirty(); } }`,
          ],
        };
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
        const targetField = assertIdent(op.target_field, "state field");
        const decl = this.getDecl(targetField);
        const variant = this.ensureClipboardReadVariant(targetField);
        const scopeOwned = this.resolveOpOwnedScope(
          decl,
          op.target_index_var,
          op.target_key_expr,
          scope,
        );
        const cbExpr = scopeOwned
          ? `Box::new(move |v| ${this.messageType}::${variant}(${scopeOwned}, v))`
          : `Box::new(${this.messageType}::${variant})`;
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::ClipboardRead(${cbExpr})`,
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
      case "widget_blur": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: "super::GpuiEffect::Blur",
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
        let onResultExpr = "None";
        if (op.target_field) {
          const targetField = assertIdent(op.target_field, "state field");
          const decl = this.getDecl(targetField);
          const variant = this.ensurePluginResultVariant(targetField);
          const scopeOwned = this.resolveOpOwnedScope(
            decl,
            op.target_index_var,
            op.target_key_expr,
            scope,
          );
          onResultExpr = scopeOwned
            ? `Some(Box::new(move |v| ${this.messageType}::${variant}(${scopeOwned}, v)))`
            : `Some(Box::new(${this.messageType}::${variant}))`;
        }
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
      if (op.op === "clipboard_read") {
        if (op.target_index_var) addIndexVar(op.target_index_var);
        if (op.target_key_expr && declHasKeyScope(op.target_field)) {
          addKeyExpr(op.target_key_expr, 1);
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
        if (op.target_field) {
          if (op.target_index_var) addIndexVar(op.target_index_var);
          if (op.target_key_expr && declHasKeyScope(op.target_field)) {
            addKeyExpr(op.target_key_expr, 1);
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
      if (op.op === "clipboard_read") {
        return {
          ...op,
          ...(op.target_index_var
            ? { target_index_var: indexSlotMap.get(op.target_index_var) ?? op.target_index_var }
            : {}),
          ...(op.target_key_expr
            ? {
                target_key_expr:
                  keySlotMap.get(JSON.stringify(op.target_key_expr)) ?? op.target_key_expr,
              }
            : {}),
        };
      }
      if (op.op === "plugin_effect") {
        return {
          ...op,
          args: op.args.map(normEffectArg),
          ...(op.target_index_var
            ? { target_index_var: indexSlotMap.get(op.target_index_var) ?? op.target_index_var }
            : {}),
          ...(op.target_key_expr
            ? {
                target_key_expr:
                  keySlotMap.get(JSON.stringify(op.target_key_expr)) ?? op.target_key_expr,
              }
            : {}),
        };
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
        ? [
            `if self.${fieldIdent}.get(&v0) != Some(&${valVar}) { self.${fieldIdent}.insert(v0, ${valVar}); __mark_dirty(); }`,
          ]
        : [
            `if self.${fieldIdent} != ${valVar} { self.${fieldIdent} = ${valVar}; __mark_dirty(); }`,
          ];
    } else if (decl.kind === "float") {
      valueType = "f32";
      bodyLines = isScoped
        ? [
            `if self.${fieldIdent}.get(&v0) != Some(&${valVar}) { self.${fieldIdent}.insert(v0, ${valVar}); __mark_dirty(); }`,
          ]
        : [
            `if self.${fieldIdent} != ${valVar} { self.${fieldIdent} = ${valVar}; __mark_dirty(); }`,
          ];
    } else if (decl.kind === "int") {
      valueType = "i32";
      bodyLines = isScoped
        ? [
            `if self.${fieldIdent}.get(&v0) != Some(&${valVar}) { self.${fieldIdent}.insert(v0, ${valVar}); __mark_dirty(); }`,
          ]
        : [
            `if self.${fieldIdent} != ${valVar} { self.${fieldIdent} = ${valVar}; __mark_dirty(); }`,
          ];
    } else if (decl.kind === "string") {
      valueType = "String";
      if (hasTemplate) {
        if (formatTemplate.includes("{}")) {
          const fmtExpr = `format!(${escapeRustString(formatSetterTemplate(formatTemplate, valVar))})`;
          bodyLines = isScoped
            ? [
                `let __next = ${fmtExpr};`,
                `if self.${fieldIdent}.get(&v0) != Some(&__next) { self.${fieldIdent}.insert(v0, __next); __mark_dirty(); }`,
              ]
            : [
                `let __next = ${fmtExpr};`,
                `if self.${fieldIdent} != __next { self.${fieldIdent} = __next; __mark_dirty(); }`,
              ];
        } else {
          const tmplLit = escapeRustString(formatTemplate);
          bodyLines = isScoped
            ? [
                `let _ = ${valVar};`,
                `if self.${fieldIdent}.get(&v0).map(String::as_str) != Some(${tmplLit}) { self.${fieldIdent}.insert(v0, ${tmplLit}.to_string()); __mark_dirty(); }`,
              ]
            : [
                `let _ = ${valVar};`,
                `if self.${fieldIdent} != ${tmplLit} { self.${fieldIdent} = ${tmplLit}.to_string(); __mark_dirty(); }`,
              ];
        }
      } else {
        bodyLines = isScoped
          ? [
              `if self.${fieldIdent}.get(&v0) != Some(&${valVar}) { self.${fieldIdent}.insert(v0, ${valVar}); __mark_dirty(); }`,
            ]
          : [
              `if self.${fieldIdent} != ${valVar} { self.${fieldIdent} = ${valVar}; __mark_dirty(); }`,
            ];
      }
    } else if (decl.kind === "text_editor") {
      valueType = "String";
      bodyLines = [
        `if self.${fieldIdent}.text() != ${valVar} { self.${fieldIdent}.set_text(${valVar}); __mark_dirty(); }`,
      ];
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
        bodyLines: [
          "let __next = v.clamp(0.1, 0.9);",
          `if self.${fieldIdent} != __next { self.${fieldIdent} = __next; __mark_dirty(); }`,
        ],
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
      `if self.${fieldIdent}.text() != v {`,
      `    self.${fieldIdent}.set_text(v);`,
      ...(syncMdIdent
        ? [`    self.${syncMdIdent} = self.${fieldIdent}.text().to_string();`]
        : []),
      ...(dirtyIdent ? [`    self.${dirtyIdent} = true;`] : []),
      "    __mark_dirty();",
      "}",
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
      bodyLines: [
        `if v < self.${fieldIdent}.len() {`,
        `    self.${fieldIdent}.remove(v);`,
        "    __mark_dirty();",
        "}",
      ],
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
    "static __DRAKI_DIRTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);",
    "",
    "#[inline]",
    "#[allow(dead_code)]",
    "fn __draki_mark_dirty() {",
    "    __DRAKI_DIRTY.store(true, std::sync::atomic::Ordering::Relaxed);",
    "}",
    "",
    "#[allow(dead_code)]",
    "pub enum GpuiEffect<M> {",
    "    None,",
    "    ClipboardWrite(String),",
    "    ClipboardRead(Box<dyn FnOnce(Option<String>) -> M>),",
    "    Focus(String),",
    "    FocusNext,",
    "    FocusPrevious,",
    "    Blur,",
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
    "    #[inline]",
    "    pub fn is_none(&self) -> bool {",
    "        match self {",
    "            Self::None => true,",
    "            Self::Batch(items) => items.iter().all(Self::is_none),",
    "            _ => false,",
    "        }",
    "    }",
    "",
    "    pub fn map<U: 'static>(self, f: fn(M) -> U) -> GpuiEffect<U> {",
    "        match self {",
    "            Self::None => GpuiEffect::None,",
    "            Self::ClipboardWrite(text) => GpuiEffect::ClipboardWrite(text),",
    "            Self::ClipboardRead(cb) => GpuiEffect::ClipboardRead(Box::new(move |v| f(cb(v)))),",
    "            Self::Focus(id) => GpuiEffect::Focus(id),",
    "            Self::FocusNext => GpuiEffect::FocusNext,",
    "            Self::FocusPrevious => GpuiEffect::FocusPrevious,",
    "            Self::Blur => GpuiEffect::Blur,",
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

  const usesDirtyTracking =
    hasMsg && implMethods.some((line) => line.includes("__mark_dirty("));
  const dirtyTrackingLines = usesDirtyTracking
    ? ["    use super::__draki_mark_dirty as __mark_dirty;", ""]
    : [];

  const modLines = [
    "#[allow(dead_code)]",
    `pub mod ${modIdent} {`,
    ...dirtyTrackingLines,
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
