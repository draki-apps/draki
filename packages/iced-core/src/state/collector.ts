import {
  StaticEvalError,
  toPascalCase,
  type EffectArgExpr,
  type IrExpr,
  type LocalStateDecl,
  type LocalStateOp,
  type LocalStructField,
  type LocalWidgetActionBinding,
} from "@draki/core";
import {
  assertIdent,
  isDeclScopedByIndex,
  isDeclScopedByKey,
  resolveStructFieldPath,
  structFieldRustType,
} from "../emit/primitives.ts";
import {
  emitSingleLocalOp,
  escapeRustString,
  formatFloat,
  isStaticStructFieldExpr,
  preferredActionVariantName,
  sanitizeVariantSeed,
} from "./ops_emit.ts";

export { escapeRustString, formatFloat };

function formatSetterTemplate(template: string, varName = "v"): string {
  return template
    .split("{}")
    .map((part) => part.replace(/\{/g, "{{").replace(/\}/g, "}}"))
    .join(`{${varName}}`);
}

export type RuntimePayloadKind =
  | "bool"
  | "int"
  | "float"
  | "string"
  | "string_list"
  | "struct"
  | "struct_list"
  | "usize";

export interface RuntimeExprPayload {
  kind: RuntimePayloadKind;
  expr: IrExpr;
  structName?: string;
  structFields?: readonly LocalStructField[];
}

export interface LocalActionRuntimeSpec {
  indexVars: string[];
  keyExprs: IrExpr[];
  exprPayloads: RuntimeExprPayload[];
}

function runtimePayloadRustType(payload: RuntimeExprPayload): string {
  if (payload.kind === "usize") return "usize";
  return structFieldRustType(payload.kind, payload.structName);
}

export function collectLocalActionRuntimeSpec(
  ops: readonly LocalStateOp[],
  getDecl: (field: string) => LocalStateDecl,
): LocalActionRuntimeSpec {
  const indexVars: string[] = [];
  const seenIdx = new Set<string>();
  const addIdx = (name?: string) => {
    if (!name) return;
    assertIdent(name, "loop index");
    if (!seenIdx.has(name)) {
      seenIdx.add(name);
      indexVars.push(name);
    }
  };
  const keyExprs: IrExpr[] = [];
  const seenKey = new Set<string>();
  const addKey = (keyExpr: IrExpr | undefined, decl?: LocalStateDecl) => {
    if (!keyExpr) return;
    if (decl && !isDeclScopedByKey(decl)) return;
    const k = JSON.stringify(keyExpr);
    if (!seenKey.has(k)) {
      seenKey.add(k);
      keyExprs.push(keyExpr);
    }
  };
  const exprPayloads: RuntimeExprPayload[] = [];

  for (const op of ops) {
    if (op.op === "remove_at") {
      const decl = getDecl(op.field);
      addIdx(op.scope_index_var);
      addIdx(op.index_var);
      addKey(op.key_expr, decl);
      if (op.index_expr !== undefined && op.index_expr.kind !== "literal_number") {
        exprPayloads.push({ kind: "usize", expr: op.index_expr });
      }
    } else if (op.op === "push_from") {
      const destDecl = getDecl(op.field);
      const srcDecl = getDecl(op.source_field);
      addIdx(op.index_var);
      addIdx(op.source_index_var);
      addKey(op.key_expr, destDecl);
      addKey(op.source_key_expr, srcDecl);
    } else if (op.op === "set_expr") {
      const decl = getDecl(op.field);
      addIdx(op.index_var);
      addKey(op.key_expr, decl);
      if (
        decl.kind === "bool" ||
        decl.kind === "int" ||
        decl.kind === "float" ||
        decl.kind === "string"
      ) {
        exprPayloads.push({ kind: decl.kind, expr: op.expr });
      } else {
        throw new StaticEvalError(
          `Dynamic setter on state field "${decl.id}" (${decl.kind}) is not supported.`,
        );
      }
    } else if (op.op === "set_struct") {
      const decl = getDecl(op.field);
      addIdx(op.index_var);
      addKey(op.key_expr, decl);
      if (decl.kind !== "struct") {
        throw new StaticEvalError(`set_struct requires a struct state field, got "${decl.kind}".`);
      }
      if (!isStaticStructFieldExpr(op.value, "struct", decl.fields)) {
        exprPayloads.push({
          kind: "struct",
          expr: op.value,
          structName: decl.struct_name,
          structFields: decl.fields,
        });
      }
    } else if (op.op === "set_struct_field") {
      const decl = getDecl(op.field);
      addIdx(op.index_var);
      addKey(op.key_expr, decl);
      if (decl.kind !== "struct") {
        throw new StaticEvalError(
          `set_struct_field requires a struct state field, got "${decl.kind}".`,
        );
      }
      const resolved = resolveStructFieldPath(
        decl.fields,
        op.field_path ?? op.struct_field,
        `set_struct_field on "${decl.id}"`,
      );
      if (
        !isStaticStructFieldExpr(op.value, resolved.field.kind, resolved.field.struct_fields)
      ) {
        exprPayloads.push({
          kind: resolved.field.kind,
          expr: op.value,
          ...(resolved.field.struct_name ? { structName: resolved.field.struct_name } : {}),
          ...(resolved.field.struct_fields ? { structFields: resolved.field.struct_fields } : {}),
        });
      }
    } else if (op.op === "push_struct") {
      const decl = getDecl(op.field);
      addIdx(op.index_var);
      addKey(op.key_expr, decl);
      if (decl.kind !== "struct_list") {
        throw new StaticEvalError(
          `push_struct requires a struct_list state field, got "${decl.kind}".`,
        );
      }
      for (const f of decl.fields) {
        const valExpr =
          Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
            ? op.fields[f.rust_name]
            : op.fields[f.name];
        if (!valExpr) {
          throw new StaticEvalError(
            `push_struct on "${decl.id}" is missing field "${f.rust_name}".`,
          );
        }
        if (!isStaticStructFieldExpr(valExpr, f.kind, f.struct_fields)) {
          exprPayloads.push({
            kind: f.kind,
            expr: valExpr,
            ...(f.struct_name ? { structName: f.struct_name } : {}),
            ...(f.struct_fields ? { structFields: f.struct_fields } : {}),
          });
        }
      }
    } else if (op.op === "update_struct_at") {
      const decl = getDecl(op.field);
      addIdx(op.index_var);
      addKey(op.key_expr, decl);
      if (decl.kind !== "struct_list") {
        throw new StaticEvalError(
          `update_struct_at requires a struct_list state field, got "${decl.kind}".`,
        );
      }
      if (op.index.kind !== "literal_number") {
        exprPayloads.push({ kind: "usize", expr: op.index });
      }
      for (const f of decl.fields) {
        const valExpr =
          Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
            ? op.fields[f.rust_name]
            : op.fields[f.name];
        if (!valExpr) continue;
        if (!isStaticStructFieldExpr(valExpr, f.kind, f.struct_fields)) {
          exprPayloads.push({
            kind: f.kind,
            expr: valExpr,
            ...(f.struct_name ? { structName: f.struct_name } : {}),
            ...(f.struct_fields ? { structFields: f.struct_fields } : {}),
          });
        }
      }
      for (const nf of op.nested_fields ?? []) {
        const resolved = resolveStructFieldPath(
          decl.fields,
          nf.field_path ?? nf.struct_field,
          `update_struct_at on "${decl.id}"`,
        );
        if (
          !isStaticStructFieldExpr(nf.value, resolved.field.kind, resolved.field.struct_fields)
        ) {
          exprPayloads.push({
            kind: resolved.field.kind,
            expr: nf.value,
            ...(resolved.field.struct_name ? { structName: resolved.field.struct_name } : {}),
            ...(resolved.field.struct_fields ? { structFields: resolved.field.struct_fields } : {}),
          });
        }
      }
    } else if (op.op === "toggle_struct_at") {
      const decl = getDecl(op.field);
      addIdx(op.index_var);
      addKey(op.key_expr, decl);
      if (op.index.kind !== "literal_number") {
        exprPayloads.push({ kind: "usize", expr: op.index });
      }
    } else if (op.op === "clipboard_write") {
      if (op.value.kind === "state") {
        const decl = getDecl(op.value.field);
        addIdx(op.value.index_var);
        addKey(op.value.key_expr, decl);
      }
    } else if (op.op === "clipboard_read") {
      const decl = getDecl(op.target_field);
      addIdx(op.target_index_var);
      addKey(op.target_key_expr, decl);
    } else if (op.op === "plugin_effect") {
      for (const arg of op.args) {
        if (arg.kind === "state") {
          const decl = getDecl(arg.field);
          addIdx(arg.index_var);
          addKey(arg.key_expr, decl);
        }
      }
      if (op.target_field) {
        const decl = getDecl(op.target_field);
        addIdx(op.target_index_var);
        addKey(op.target_key_expr, decl);
      }
    } else {
      const decl = "field" in op ? getDecl(op.field) : undefined;
      if ("index_var" in op) addIdx(op.index_var);
      if ("key_expr" in op) addKey(op.key_expr, decl);
    }
  }

  return { indexVars, keyExprs, exprPayloads };
}

function normalizeOpForDedup(
  op: LocalStateOp,
  getDecl: (field: string) => LocalStateDecl,
  idxSlot: ReadonlyMap<string, string>,
  keySlot: ReadonlyMap<string, string>,
  nextExprSlot: () => string,
): unknown {
  const normIdx = (v?: string) => (v !== undefined ? (idxSlot.get(v) ?? v) : undefined);
  const normKey = (k?: IrExpr) => (k !== undefined ? (keySlot.get(JSON.stringify(k)) ?? k) : undefined);
  const normEffectArg = (a: EffectArgExpr): unknown => {
    if (a.kind !== "state") return a;
    return {
      ...a,
      ...(a.index_var !== undefined ? { index_var: normIdx(a.index_var) } : {}),
      ...(a.key_expr !== undefined ? { key_expr: normKey(a.key_expr) } : {}),
    };
  };
  switch (op.op) {
    case "set_expr":
      return {
        op: "set_expr",
        field: op.field,
        value_kind: op.value_kind,
        expr: nextExprSlot(),
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.key_expr !== undefined ? { key_expr: normKey(op.key_expr) } : {}),
      };
    case "remove_at":
      return {
        ...op,
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.scope_index_var !== undefined
          ? { scope_index_var: normIdx(op.scope_index_var) }
          : {}),
        ...(op.key_expr !== undefined ? { key_expr: normKey(op.key_expr) } : {}),
        ...(op.index_expr !== undefined
          ? {
              index_expr:
                op.index_expr.kind === "literal_number" ? op.index_expr : nextExprSlot(),
            }
          : {}),
      };
    case "push_from":
      return {
        ...op,
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.source_index_var !== undefined
          ? { source_index_var: normIdx(op.source_index_var) }
          : {}),
        ...(op.key_expr !== undefined ? { key_expr: normKey(op.key_expr) } : {}),
        ...(op.source_key_expr !== undefined
          ? { source_key_expr: normKey(op.source_key_expr) }
          : {}),
      };
    case "set_struct": {
      const decl = getDecl(op.field);
      const isStatic =
        decl.kind === "struct" && isStaticStructFieldExpr(op.value, "struct", decl.fields);
      return {
        op: "set_struct",
        field: op.field,
        value: isStatic ? op.value : nextExprSlot(),
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.key_expr !== undefined ? { key_expr: normKey(op.key_expr) } : {}),
      };
    }
    case "set_struct_field": {
      const decl = getDecl(op.field);
      const resolved =
        decl.kind === "struct"
          ? resolveStructFieldPath(
              decl.fields,
              op.field_path ?? op.struct_field,
              `set_struct_field on "${op.field}"`,
            )
          : undefined;
      const isStatic = resolved
        ? isStaticStructFieldExpr(op.value, resolved.field.kind, resolved.field.struct_fields)
        : isStaticStructFieldExpr(op.value, op.value_kind);
      return {
        op: "set_struct_field",
        field: op.field,
        struct_field: op.struct_field,
        ...(op.field_path !== undefined ? { field_path: op.field_path } : {}),
        value_kind: op.value_kind,
        value: isStatic ? op.value : nextExprSlot(),
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.key_expr !== undefined ? { key_expr: normKey(op.key_expr) } : {}),
      };
    }
    case "push_struct": {
      const decl = getDecl(op.field);
      const normFields: Record<string, unknown> = {};
      if (decl.kind === "struct_list") {
        for (const f of decl.fields) {
          const valExpr =
            Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
              ? op.fields[f.rust_name]!
              : op.fields[f.name]!;
          normFields[f.rust_name] = isStaticStructFieldExpr(valExpr, f.kind, f.struct_fields)
            ? valExpr
            : nextExprSlot();
        }
      }
      return {
        op: "push_struct",
        field: op.field,
        fields: normFields,
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.key_expr !== undefined ? { key_expr: normKey(op.key_expr) } : {}),
      };
    }
    case "update_struct_at": {
      const decl = getDecl(op.field);
      const normIndex = op.index.kind === "literal_number" ? op.index : nextExprSlot();
      const normFields: Record<string, unknown> = {};
      const normNested: Array<Record<string, unknown>> = [];
      if (decl.kind === "struct_list") {
        for (const f of decl.fields) {
          const valExpr =
            Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
              ? op.fields[f.rust_name]
              : op.fields[f.name];
          if (!valExpr) continue;
          normFields[f.rust_name] = isStaticStructFieldExpr(valExpr, f.kind, f.struct_fields)
            ? valExpr
            : nextExprSlot();
        }
        for (const nf of op.nested_fields ?? []) {
          const resolved = resolveStructFieldPath(
            decl.fields,
            nf.field_path ?? nf.struct_field,
            `update_struct_at on "${op.field}"`,
          );
          normNested.push({
            field_path: nf.field_path,
            struct_field: nf.struct_field,
            value_kind: nf.value_kind,
            value: isStaticStructFieldExpr(
              nf.value,
              resolved.field.kind,
              resolved.field.struct_fields,
            )
              ? nf.value
              : nextExprSlot(),
          });
        }
      }
      return {
        op: "update_struct_at",
        field: op.field,
        index: normIndex,
        fields: normFields,
        ...(normNested.length > 0 ? { nested_fields: normNested } : {}),
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.key_expr !== undefined ? { key_expr: normKey(op.key_expr) } : {}),
      };
    }
    case "toggle_struct_at":
      return {
        op: "toggle_struct_at",
        field: op.field,
        index: op.index.kind === "literal_number" ? op.index : nextExprSlot(),
        struct_field: op.struct_field,
        ...(op.field_path !== undefined ? { field_path: op.field_path } : {}),
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.key_expr !== undefined ? { key_expr: normKey(op.key_expr) } : {}),
      };
    case "clipboard_write":
      return { ...op, value: normEffectArg(op.value) };
    case "clipboard_read":
      return {
        ...op,
        ...(op.target_index_var !== undefined
          ? { target_index_var: normIdx(op.target_index_var) }
          : {}),
        ...(op.target_key_expr !== undefined
          ? { target_key_expr: normKey(op.target_key_expr) }
          : {}),
      };
    case "plugin_effect":
      return {
        ...op,
        args: op.args.map(normEffectArg),
        ...(op.target_index_var !== undefined
          ? { target_index_var: normIdx(op.target_index_var) }
          : {}),
        ...(op.target_key_expr !== undefined
          ? { target_key_expr: normKey(op.target_key_expr) }
          : {}),
      };
    default:
      return {
        ...op,
        ...("index_var" in op && op.index_var !== undefined
          ? { index_var: normIdx(op.index_var) }
          : {}),
        ...("key_expr" in op && op.key_expr !== undefined
          ? { key_expr: normKey(op.key_expr) }
          : {}),
      };
  }
}

export interface EmittedMsgVariant {
  variantName: string;
  payloadType?: string;
  payloadTypes?: string[];
  bodyLines: string[];
  taskExprs: string[];
  textEditorEdit?: {
    field: string;
    syncMarkdownField?: string;
    dirtyField?: string;
  };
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
  public pluginDispatchVariant?: string;
  public pluginDispatchIdxVariant?: string;
  public pluginDispatchKeyVariant?: string;
  public readonly cachedTextEditors = new Set<string>();

  constructor(
    public readonly decls: readonly LocalStateDecl[],
    private readonly messageType = "Message",
  ) {
    this.declMap = new Map(decls.map((d) => [d.id, d]));
  }

  public get updateParams(): string[] {
    return Array.from(this.updateParamSet);
  }

  public markTextEditorCached(field: string): string {
    const ident = assertIdent(field, "state field");
    this.cachedTextEditors.add(ident);
    return `__draki_text_${ident}`;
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

  public getDecl(field: string): LocalStateDecl {
    const ident = assertIdent(field, "state field");
    const decl = this.declMap.get(ident);
    if (!decl) {
      throw new StaticEvalError(`Action references unknown useUiState field "${ident}".`);
    }
    return decl;
  }

  private emitEffectArgExpr(
    arg: EffectArgExpr,
    idxParamMap?: ReadonlyMap<string, string>,
    keyParamMap?: ReadonlyMap<string, string>,
  ): string {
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
        let keyRef: string | undefined;
        if (arg.key_expr !== undefined && isDeclScopedByKey(decl)) {
          const kp = keyParamMap?.get(JSON.stringify(arg.key_expr));
          if (!kp) {
            throw new StaticEvalError(
              `Missing key parameter for keyed scoped state "${field}" in effect argument.`,
            );
          }
          keyRef = `&${kp}`;
        } else if (arg.index_var !== undefined && isDeclScopedByIndex(decl)) {
          const idxParam = idxParamMap?.get(arg.index_var);
          if (!idxParam) {
            throw new StaticEvalError(
              `Missing index parameter for scoped state "${field}" in effect argument.`,
            );
          }
          keyRef = `&${idxParam}`;
        }
        if (keyRef) {
          if (decl.kind === "string") {
            return `self.${field}.get(${keyRef}).cloned().unwrap_or_else(|| ${escapeRustString(decl.initial)}.to_string())`;
          }
          if (decl.kind === "string_list") {
            const items = decl.initial
              .map((s) => `${escapeRustString(s)}.to_string()`)
              .join(", ");
            return `self.${field}.get(${keyRef}).cloned().unwrap_or_else(|| vec![${items}])`;
          }
          if (decl.kind === "bool") {
            return `self.${field}.get(${keyRef}).copied().unwrap_or(${decl.initial})`;
          }
          if (decl.kind === "int") {
            return `self.${field}.get(${keyRef}).copied().unwrap_or(${Math.round(decl.initial)}_i32)`;
          }
          if (decl.kind === "float") {
            return `self.${field}.get(${keyRef}).copied().unwrap_or(${formatFloat(decl.initial)})`;
          }
        }
        if (decl.kind === "string" || decl.kind === "string_list") {
          return `self.${field}.clone()`;
        }
        if (decl.kind === "text_editor") return `self.${field}.text()`;
        return `self.${field}`;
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

  private emitEffectArgAsString(
    arg: EffectArgExpr,
    idxParamMap?: ReadonlyMap<string, string>,
    keyParamMap?: ReadonlyMap<string, string>,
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
        let keyRef: string | undefined;
        if (arg.key_expr !== undefined && isDeclScopedByKey(decl)) {
          const kp = keyParamMap?.get(JSON.stringify(arg.key_expr));
          if (!kp) {
            throw new StaticEvalError(
              `Missing key parameter for keyed scoped state "${field}" in effect argument.`,
            );
          }
          keyRef = `&${kp}`;
        } else if (arg.index_var !== undefined && isDeclScopedByIndex(decl)) {
          const idxParam = idxParamMap?.get(arg.index_var);
          if (!idxParam) {
            throw new StaticEvalError(
              `Missing index parameter for scoped state "${field}" in effect argument.`,
            );
          }
          keyRef = `&${idxParam}`;
        }
        if (keyRef) {
          if (decl.kind === "string") {
            return `self.${field}.get(${keyRef}).cloned().unwrap_or_else(|| ${escapeRustString(decl.initial)}.to_string())`;
          }
          if (decl.kind === "string_list") {
            return `self.${field}.get(${keyRef}).map(|v| v.join(",")).unwrap_or_else(|| ${escapeRustString(decl.initial.join(","))}.to_string())`;
          }
          if (decl.kind === "bool") {
            return `self.${field}.get(${keyRef}).copied().unwrap_or(${decl.initial}).to_string()`;
          }
          if (decl.kind === "int") {
            return `self.${field}.get(${keyRef}).copied().unwrap_or(${Math.round(decl.initial)}_i32).to_string()`;
          }
          if (decl.kind === "float") {
            return `self.${field}.get(${keyRef}).copied().unwrap_or(${formatFloat(decl.initial)}).to_string()`;
          }
        }
        switch (decl.kind) {
          case "string":
            return `self.${field}.clone()`;
          case "text_editor":
            return `self.${field}.text()`;
          case "string_list":
            return `self.${field}.join(",")`;
          case "bool":
          case "int":
          case "float":
            return `self.${field}.to_string()`;
          case "struct":
          case "struct_list":
          case "markdown_items":
          case "qr_data":
          case "combo_box":
          case "pane_grid":
            throw new StaticEvalError(
              `State field "${field}" (${decl.kind}) cannot be converted to a string effect argument in Iced.`,
            );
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

  private ensureClipboardReadVariant(targetField: string): string {
    const existing = this.clipReadVariantByField.get(targetField);
    if (existing) return existing;

    const decl = this.getDecl(targetField);
    const variantName = this.allocateVariantName(`Clipboard_${targetField}`);
    if (isDeclScopedByKey(decl)) {
      this.variants.push({
        variantName,
        payloadTypes: ["String", "Option<String>"],
        bodyLines: ["if let Some(text) = v1 {", `    self.${targetField}.insert(v0, text);`, "}"],
        taskExprs: [],
      });
    } else if (isDeclScopedByIndex(decl)) {
      this.variants.push({
        variantName,
        payloadTypes: ["usize", "Option<String>"],
        bodyLines: ["if let Some(text) = v1 {", `    self.${targetField}.insert(v0, text);`, "}"],
        taskExprs: [],
      });
    } else {
      this.variants.push({
        variantName,
        payloadType: "Option<String>",
        bodyLines: ["if let Some(text) = v {", `    self.${targetField} = text;`, "}"],
        taskExprs: [],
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
    if (isDeclScopedByKey(decl)) {
      this.variants.push({
        variantName,
        payloadTypes: ["String", "Option<String>"],
        bodyLines: ["if let Some(value) = v1 {", `    self.${targetField}.insert(v0, value);`, "}"],
        taskExprs: [],
      });
    } else if (isDeclScopedByIndex(decl)) {
      this.variants.push({
        variantName,
        payloadTypes: ["usize", "Option<String>"],
        bodyLines: ["if let Some(value) = v1 {", `    self.${targetField}.insert(v0, value);`, "}"],
        taskExprs: [],
      });
    } else {
      this.variants.push({
        variantName,
        payloadType: "Option<String>",
        bodyLines: ["if let Some(value) = v {", `    self.${targetField} = value;`, "}"],
        taskExprs: [],
      });
    }
    this.pluginResultVariantByField.set(targetField, variantName);
    return variantName;
  }

  private ensurePluginDispatchVariant(): string {
    if (this.pluginDispatchVariant) return this.pluginDispatchVariant;
    const variantName = this.allocateVariantName("Emit_plugin_event");
    this.variants.push({
      variantName,
      payloadTypes: [
        "draki_runtime::PluginEvent",
        `Option<fn(Option<String>) -> ${this.messageType}>`,
      ],
      bodyLines: ["let _ = (v0, v1);"],
      taskExprs: [],
    });
    this.pluginDispatchVariant = variantName;
    return variantName;
  }

  private ensurePluginDispatchIdxVariant(): string {
    if (this.pluginDispatchIdxVariant) return this.pluginDispatchIdxVariant;
    const variantName = this.allocateVariantName("Emit_plugin_event_idx");
    this.variants.push({
      variantName,
      payloadTypes: [
        "draki_runtime::PluginEvent",
        "usize",
        `fn(usize, Option<String>) -> ${this.messageType}`,
      ],
      bodyLines: ["let _ = (v0, v1, v2);"],
      taskExprs: [],
    });
    this.pluginDispatchIdxVariant = variantName;
    return variantName;
  }

  private ensurePluginDispatchKeyVariant(): string {
    if (this.pluginDispatchKeyVariant) return this.pluginDispatchKeyVariant;
    const variantName = this.allocateVariantName("Emit_plugin_event_key");
    this.variants.push({
      variantName,
      payloadTypes: [
        "draki_runtime::PluginEvent",
        "String",
        `fn(String, Option<String>) -> ${this.messageType}`,
      ],
      bodyLines: ["let _ = (v0, v1, v2);"],
      taskExprs: [],
    });
    this.pluginDispatchKeyVariant = variantName;
    return variantName;
  }

  public registerAction(ops: readonly LocalStateOp[]): string {
    const getDecl = (f: string) => this.getDecl(f);
    const spec = collectLocalActionRuntimeSpec(ops, getDecl);
    const totalPayloads =
      spec.indexVars.length + spec.keyExprs.length + spec.exprPayloads.length;
    const idxSlot = new Map<string, string>();
    const idxParamMap = new Map<string, string>();
    spec.indexVars.forEach((varName, i) => {
      idxSlot.set(varName, `$idx${i}`);
      idxParamMap.set(varName, totalPayloads === 1 ? "v" : `v${i}`);
    });
    const keySlot = new Map<string, string>();
    const keyParamMap = new Map<string, string>();
    spec.keyExprs.forEach((keyExpr, i) => {
      const serialized = JSON.stringify(keyExpr);
      const slotIndex = spec.indexVars.length + i;
      keySlot.set(serialized, `$key${i}`);
      keyParamMap.set(serialized, totalPayloads === 1 ? "v" : `v${slotIndex}`);
    });

    let dedupExprIdx = 0;
    const normalizedOps = ops.map((op) =>
      normalizeOpForDedup(op, getDecl, idxSlot, keySlot, () => `$arg${dedupExprIdx++}`),
    );
    const key = `action:${JSON.stringify(normalizedOps)}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const payloadTypes: string[] = [];
    for (let i = 0; i < spec.indexVars.length; i++) {
      payloadTypes.push("usize");
    }
    for (let i = 0; i < spec.keyExprs.length; i++) {
      payloadTypes.push("String");
    }
    for (const ep of spec.exprPayloads) {
      payloadTypes.push(runtimePayloadRustType(ep));
    }

    // Count how many ops reference each serialized key_expr so single-op uses can move
    // without cloning while multi-op batches clone safely.
    const keyOpUseCount = new Map<string, number>();
    for (const op of ops) {
      const opKeys = new Set<string>();
      const addOpKey = (ke?: IrExpr) => {
        if (ke) opKeys.add(JSON.stringify(ke));
      };
      if ("key_expr" in op) addOpKey(op.key_expr);
      if (op.op === "push_from") addOpKey(op.source_key_expr);
      if (op.op === "clipboard_write" && op.value.kind === "state") addOpKey(op.value.key_expr);
      if (op.op === "clipboard_read") addOpKey(op.target_key_expr);
      if (op.op === "plugin_effect") {
        for (const arg of op.args) {
          if (arg.kind === "state") addOpKey(arg.key_expr);
        }
        addOpKey(op.target_key_expr);
      }
      for (const k of opKeys) {
        if (keyParamMap.has(k)) {
          keyOpUseCount.set(k, (keyOpUseCount.get(k) ?? 0) + 1);
        }
      }
    }

    let nextExprOffset = 0;
    const preferred = preferredActionVariantName(ops, this.variants.length);
    const variantName = this.allocateVariantName(preferred);
    const bodyLines: string[] = [];
    const taskExprs: string[] = [];
    const cb = {
      getDecl,
      emitEffectArgExpr: (a: EffectArgExpr) =>
        this.emitEffectArgExpr(a, idxParamMap, keyParamMap),
      emitEffectArgAsString: (a: EffectArgExpr) =>
        this.emitEffectArgAsString(a, idxParamMap, keyParamMap),
      ensureClipboardReadVariant: (f: string) => this.ensureClipboardReadVariant(f),
      ensurePluginResultVariant: (f: string) => this.ensurePluginResultVariant(f),
      ensurePluginDispatchVariant: () => this.ensurePluginDispatchVariant(),
      ensurePluginDispatchIdxVariant: () => this.ensurePluginDispatchIdxVariant(),
      ensurePluginDispatchKeyVariant: () => this.ensurePluginDispatchKeyVariant(),
      resolveIndexParam: (indexVar: string) => {
        const param = idxParamMap.get(indexVar);
        if (!param) {
          throw new StaticEvalError(`Unresolved loop index parameter "${indexVar}".`);
        }
        return param;
      },
      resolveKeyParamOwned: (keyExpr: IrExpr) => {
        const k = JSON.stringify(keyExpr);
        const param = keyParamMap.get(k);
        if (!param) {
          throw new StaticEvalError(`Unresolved keyed scope parameter.`);
        }
        return (keyOpUseCount.get(k) ?? 0) > 1 ? `${param}.clone()` : param;
      },
      resolveKeyParamRef: (keyExpr: IrExpr) => {
        const k = JSON.stringify(keyExpr);
        const param = keyParamMap.get(k);
        if (!param) {
          throw new StaticEvalError(`Unresolved keyed scope parameter.`);
        }
        return `&${param}`;
      },
      nextExprParam: () => {
        const slot = spec.indexVars.length + spec.keyExprs.length + nextExprOffset++;
        return totalPayloads === 1 ? "v" : `v${slot}`;
      },
      messageType: this.messageType,
      markAsync: () => {
        this.hasAsyncOps = true;
      },
    };
    let prevWasClipboard = false;
    for (const op of ops) {
      const emitted = emitSingleLocalOp(op, cb);
      bodyLines.push(...emitted.bodyLines);
      const isClipboard = op.op === "clipboard_write" || op.op === "clipboard_read";
      if (emitted.taskExpr) {
        if (isClipboard && prevWasClipboard && taskExprs.length > 0) {
          const prevTask = taskExprs[taskExprs.length - 1]!;
          taskExprs[taskExprs.length - 1] = `(${prevTask}).chain(${emitted.taskExpr})`;
        } else {
          taskExprs.push(emitted.taskExpr);
        }
        prevWasClipboard = isClipboard;
      }
    }
    this.variants.push({
      variantName,
      ...(payloadTypes.length === 1
        ? { payloadType: payloadTypes[0]! }
        : payloadTypes.length > 1
          ? { payloadTypes }
          : {}),
      bodyLines,
      taskExprs,
    });
    this.dedupKeyToVariant.set(key, variantName);
    return variantName;
  }

  public registerSetter(
    field: string,
    formatTemplate?: string,
    scoped: boolean | "index" | "key" = false,
  ): string {
    const fieldIdent = assertIdent(field, "state field");
    const decl = this.getDecl(fieldIdent);
    const scopeMode: "none" | "index" | "key" =
      scoped === "key"
        ? "key"
        : scoped === true || scoped === "index"
          ? "index"
          : isDeclScopedByKey(decl)
            ? "key"
            : isDeclScopedByIndex(decl)
              ? "index"
              : "none";
    const isScoped = scopeMode !== "none";
    const hasTemplate = formatTemplate !== undefined;
    const scopeTag =
      scopeMode === "key" ? ":scoped_key" : scopeMode === "index" ? ":scoped" : "";
    const key = hasTemplate
      ? `setter:${fieldIdent}${scopeTag}:fmt:${formatTemplate}`
      : `setter:${fieldIdent}${scopeTag}:raw`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    let valueType: string;
    let bodyLines: string[];
    const valVar = isScoped ? "v1" : "v";

    if (decl.kind === "bool") {
      valueType = "bool";
      bodyLines = isScoped
        ? [`if self.${fieldIdent}.get(&v0) != Some(&${valVar}) { self.${fieldIdent}.insert(v0, ${valVar}); }`]
        : [`if self.${fieldIdent} != ${valVar} { self.${fieldIdent} = ${valVar}; }`];
    } else if (decl.kind === "float") {
      valueType = "f32";
      bodyLines = isScoped
        ? [`if self.${fieldIdent}.get(&v0) != Some(&${valVar}) { self.${fieldIdent}.insert(v0, ${valVar}); }`]
        : [`if self.${fieldIdent} != ${valVar} { self.${fieldIdent} = ${valVar}; }`];
    } else if (decl.kind === "int") {
      valueType = "i32";
      bodyLines = isScoped
        ? [`if self.${fieldIdent}.get(&v0) != Some(&${valVar}) { self.${fieldIdent}.insert(v0, ${valVar}); }`]
        : [`if self.${fieldIdent} != ${valVar} { self.${fieldIdent} = ${valVar}; }`];
    } else if (decl.kind === "string") {
      valueType = "String";
      if (hasTemplate) {
        if (formatTemplate.includes("{}")) {
          const fmtExpr = `format!(${escapeRustString(formatSetterTemplate(formatTemplate, valVar))})`;
          bodyLines = isScoped
            ? [
                `let __next = ${fmtExpr};`,
                `if self.${fieldIdent}.get(&v0) != Some(&__next) { self.${fieldIdent}.insert(v0, __next); }`,
              ]
            : [
                `let __next = ${fmtExpr};`,
                `if self.${fieldIdent} != __next { self.${fieldIdent} = __next; }`,
              ];
        } else {
          const tmplLit = escapeRustString(formatTemplate);
          bodyLines = isScoped
            ? [
                `let _ = ${valVar};`,
                `if self.${fieldIdent}.get(&v0).map(String::as_str) != Some(${tmplLit}) { self.${fieldIdent}.insert(v0, ${tmplLit}.to_string()); }`,
              ]
            : [
                `let _ = ${valVar};`,
                `if self.${fieldIdent} != ${tmplLit} { self.${fieldIdent} = ${tmplLit}.to_string(); }`,
              ];
        }
      } else {
        bodyLines = isScoped
          ? [`if self.${fieldIdent}.get(&v0) != Some(&${valVar}) { self.${fieldIdent}.insert(v0, ${valVar}); }`]
          : [`if self.${fieldIdent} != ${valVar} { self.${fieldIdent} = ${valVar}; }`];
      }
    } else {
      throw new StaticEvalError(
        `State field "${fieldIdent}" (${decl.kind}) cannot be used directly as a payload setter.`,
      );
    }

    const variantName = this.allocateVariantName(
      hasTemplate ? `Format_${fieldIdent}` : `Set_${fieldIdent}`,
    );
    const keyType = scopeMode === "key" ? "String" : "usize";
    this.variants.push({
      variantName,
      ...(isScoped ? { payloadTypes: [keyType, valueType] } : { payloadType: valueType }),
      bodyLines,
      taskExprs: [],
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

    let preferred: string;
    let payloadType: string;
    let bodyLines: string[];

    if (widgetKind === "pane_grid_resize") {
      preferred = `Resize_${fieldIdent}`;
      payloadType = "iced::widget::pane_grid::ResizeEvent";
      bodyLines = [`self.${fieldIdent}.resize(v.split, v.ratio);`];
    } else if (widgetKind === "pane_grid_drag") {
      preferred = `Drag_${fieldIdent}`;
      payloadType = "iced::widget::pane_grid::DragEvent";
      bodyLines = [
        "if let iced::widget::pane_grid::DragEvent::Dropped { pane, target } = v {",
        `    self.${fieldIdent}.drop(pane, target);`,
        "}",
      ];
    } else {
      preferred = `Edit_${fieldIdent}`;
      payloadType = "iced::widget::text_editor::Action";
      bodyLines = [`self.${fieldIdent}.perform(v);`];
      const variantName = this.allocateVariantName(preferred);
      this.variants.push({
        variantName,
        payloadType,
        bodyLines,
        taskExprs: [],
        textEditorEdit: {
          field: fieldIdent,
          syncMarkdownField: syncMdIdent,
          dirtyField: dirtyIdent,
        },
      });
      this.dedupKeyToVariant.set(key, variantName);
      return variantName;
    }

    const variantName = this.allocateVariantName(preferred);
    this.variants.push({ variantName, payloadType, bodyLines, taskExprs: [] });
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
        "}",
      ],
      taskExprs: [],
    });
    this.dedupKeyToVariant.set(key, variantName);
    return variantName;
  }
}
