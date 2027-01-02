import {
  emitI18nJsonValueExpr,
  emitPluginPayloadExpr as emitSharedPluginPayload,
  sanitizeVariantSeed,
  StaticEvalError,
  toSnakeCase,
  type EffectArgExpr,
  type IrExpr,
  type LocalStateDecl,
  type LocalStateOp,
  type LocalStructField,
  type LocalStructFieldKind,
} from "@draki/core";
import {
  assertIdent,
  emitStructInitExpr,
  emitStructListInitExpr,
  escapeRustString,
  formatFloat,
  isDeclScopedByIndex,
  isDeclScopedByKey,
  resolveStructFieldPath,
} from "../emit/primitives.ts";

export { escapeRustString, formatFloat, sanitizeVariantSeed };

export function isStaticStructFieldExpr(
  expr: IrExpr,
  kind: LocalStructFieldKind,
  structFields?: readonly LocalStructField[],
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
    case "struct": {
      if (expr.kind !== "literal_struct" || !structFields) return false;
      return structFields.every((f) => {
        const valExpr = Object.prototype.hasOwnProperty.call(expr.fields, f.rust_name)
          ? expr.fields[f.rust_name]
          : expr.fields[f.name];
        return valExpr !== undefined && isStaticStructFieldExpr(valExpr, f.kind, f.struct_fields);
      });
    }
    case "struct_list": {
      if (expr.kind !== "literal_struct_list" || !structFields) return false;
      return expr.items.every((item) =>
        structFields.every((f) => {
          const valExpr = Object.prototype.hasOwnProperty.call(item, f.rust_name)
            ? item[f.rust_name]
            : item[f.name];
          return valExpr !== undefined && isStaticStructFieldExpr(valExpr, f.kind, f.struct_fields);
        }),
      );
    }
  }
}

export function emitStaticStructFieldExpr(
  expr: IrExpr,
  kind: LocalStructFieldKind,
  structName?: string,
  structFields?: readonly LocalStructField[],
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
      const vals = (expr as Extract<IrExpr, { kind: "literal_string_list" }>).values;
      if (vals.length === 0) return "Vec::new()";
      return `vec![${vals.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}]`;
    }
    case "struct": {
      const lit = expr as Extract<IrExpr, { kind: "literal_struct" }>;
      const targetStructName = structName ?? lit.struct_name;
      if (!targetStructName || !structFields) {
        throw new StaticEvalError(`Static literal_struct is missing struct_name or struct_fields.`);
      }
      const structIdent = assertIdent(targetStructName, "struct");
      const assigns = structFields.map((f) => {
        const rustField = assertIdent(toSnakeCase(f.rust_name), "struct field");
        const valExpr = Object.prototype.hasOwnProperty.call(lit.fields, f.rust_name)
          ? lit.fields[f.rust_name]!
          : lit.fields[f.name]!;
        return `${rustField}: ${emitStaticStructFieldExpr(valExpr, f.kind, f.struct_name, f.struct_fields)}`;
      });
      return `${structIdent} { ${assigns.join(", ")} }`;
    }
    case "struct_list": {
      const lit = expr as Extract<IrExpr, { kind: "literal_struct_list" }>;
      if (lit.items.length === 0) return "Vec::new()";
      const targetStructName = structName ?? lit.struct_name;
      if (!targetStructName || !structFields) {
        throw new StaticEvalError(
          `Static literal_struct_list is missing struct_name or struct_fields.`,
        );
      }
      const structIdent = assertIdent(targetStructName, "struct");
      const items = lit.items.map((row) => {
        const assigns = structFields.map((f) => {
          const rustField = assertIdent(toSnakeCase(f.rust_name), "struct field");
          const valExpr = Object.prototype.hasOwnProperty.call(row, f.rust_name)
            ? row[f.rust_name]!
            : row[f.name]!;
          return `${rustField}: ${emitStaticStructFieldExpr(valExpr, f.kind, f.struct_name, f.struct_fields)}`;
        });
        return `${structIdent} { ${assigns.join(", ")} }`;
      });
      return `vec![${items.join(", ")}]`;
    }
  }
}

function emitEffectArgForFormat(arg: EffectArgExpr, cb: OpEmitCallbacks): string {
  const raw = cb.emitEffectArgAsString(arg);
  if (raw.endsWith(".to_string()")) {
    return raw.slice(0, -".to_string()".length);
  }
  if (raw.endsWith(".clone()")) {
    return `&${raw.slice(0, -".clone()".length)}`;
  }
  return raw;
}

function emitEffectArgAsStrRef(arg: EffectArgExpr, cb: OpEmitCallbacks): string {
  const raw = cb.emitEffectArgAsString(arg);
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

function emitStateScalarAccess(
  field: string,
  decl: LocalStateDecl,
  indexVar: string | undefined,
  keyExpr: IrExpr | undefined,
  cb: OpEmitCallbacks,
): string {
  let keyRef: string | undefined;
  if (keyExpr !== undefined && isDeclScopedByKey(decl)) {
    keyRef = cb.resolveKeyParamRef(keyExpr);
  } else if (indexVar !== undefined && isDeclScopedByIndex(decl)) {
    keyRef = `&${cb.resolveIndexParam(indexVar)}`;
  }
  if (!keyRef) return `self.${field}`;
  switch (decl.kind) {
    case "bool":
      return `self.${field}.get(${keyRef}).copied().unwrap_or(${decl.initial})`;
    case "int":
      return `self.${field}.get(${keyRef}).copied().unwrap_or(${Math.round(decl.initial)}_i32)`;
    case "float":
      return `self.${field}.get(${keyRef}).copied().unwrap_or(${formatFloat(decl.initial)})`;
    default:
      return `self.${field}`;
  }
}

function emitPluginPayloadExpr(
  op: Extract<LocalStateOp, { op: "plugin_effect" }>,
  cb: OpEmitCallbacks,
): string {
  const strRef = (arg: EffectArgExpr) => emitEffectArgAsStrRef(arg, cb);
  const readNumeric = (
    arg: Extract<EffectArgExpr, { kind: "state" }>,
    kind: "bool" | "int" | "float",
  ): string | undefined => {
    const field = assertIdent(arg.field, "state field");
    const decl = cb.getDecl(field);
    if (decl.kind !== kind) return undefined;
    const acc = emitStateScalarAccess(field, decl, arg.index_var, arg.key_expr, cb);
    if (kind !== "float") return acc;
    return `if ${acc}.is_finite() { ${acc}.to_string() } else { super::__draki_json_string(&${acc}.to_string()) }`;
  };
  return emitSharedPluginPayload(op, {
    strRef,
    valueExpr: (arg) => cb.emitEffectArgExpr(arg),
    asString: (arg) => cb.emitEffectArgAsString(arg),
    formatArg: (arg) => emitEffectArgForFormat(arg, cb),
    jsonValue: (arg, hint) =>
      emitI18nJsonValueExpr(arg, hint, {
        strRef,
        readBoolState: (stateArg) => readNumeric(stateArg, "bool"),
        readIntState: (stateArg) => readNumeric(stateArg, "int"),
        readFloatState: (stateArg) => readNumeric(stateArg, "float"),
      }),
  });
}

export interface OpEmitCallbacks {
  getDecl(field: string): LocalStateDecl;
  emitEffectArgExpr(arg: EffectArgExpr): string;
  emitEffectArgAsString(arg: EffectArgExpr): string;
  ensureClipboardReadVariant(targetField: string): string;
  ensurePluginResultVariant(targetField: string): string;
  ensurePluginDispatchVariant(): string;
  ensurePluginDispatchIdxVariant(): string;
  ensurePluginDispatchKeyVariant(): string;
  resolveIndexParam(indexVar: string): string;
  resolveKeyParamOwned(keyExpr: IrExpr): string;
  resolveKeyParamRef(keyExpr: IrExpr): string;
  nextExprParam(): string;
  messageType: string;
  markAsync(): void;
}

function emitEntryOrInitString(field: string, keyExpr: string, initial: string): string {
  return initial.length === 0
    ? `self.${field}.entry(${keyExpr}).or_default()`
    : `self.${field}.entry(${keyExpr}).or_insert_with(|| ${escapeRustString(initial)}.to_string())`;
}

function emitEntryOrInitList(field: string, keyExpr: string, initial: readonly string[]): string {
  if (initial.length === 0) return `self.${field}.entry(${keyExpr}).or_default()`;
  const items = initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
  return `self.${field}.entry(${keyExpr}).or_insert_with(|| vec![${items}])`;
}

interface ResolvedScopeKey {
  owned: () => string;
  ref: () => string;
}

function resolveOpScopeKey(
  decl: LocalStateDecl,
  indexVar: string | undefined,
  keyExpr: IrExpr | undefined,
  cb: OpEmitCallbacks,
): ResolvedScopeKey | undefined {
  if (keyExpr !== undefined && isDeclScopedByKey(decl)) {
    return {
      owned: () => cb.resolveKeyParamOwned(keyExpr),
      ref: () => cb.resolveKeyParamRef(keyExpr),
    };
  }
  if (indexVar !== undefined && isDeclScopedByIndex(decl)) {
    return {
      owned: () => cb.resolveIndexParam(indexVar),
      ref: () => `&${cb.resolveIndexParam(indexVar)}`,
    };
  }
  return undefined;
}

export function emitSingleLocalOp(
  op: LocalStateOp,
  cb: OpEmitCallbacks,
): { bodyLines: string[]; taskExpr?: string } {
  switch (op.op) {
    case "set_bool": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; if self.${field}.get(&__k) != Some(&${op.value}) { self.${field}.insert(__k, ${op.value}); } }`,
          ],
        };
      }
      const cond = op.value ? `!self.${field}` : `self.${field}`;
      return { bodyLines: [`if ${cond} { self.${field} = ${op.value}; }`] };
    }
    case "toggle": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope && decl.kind === "bool") {
        return {
          bodyLines: [
            "{",
            `    let __entry = self.${field}.entry(${scope.owned()}).or_insert(${decl.initial});`,
            "    *__entry = !*__entry;",
            "}",
          ],
        };
      }
      return { bodyLines: [`self.${field} = !self.${field};`] };
    }
    case "set_number": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const lit = decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}`;
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; if self.${field}.get(&__k) != Some(&${lit}) { self.${field}.insert(__k, ${lit}); } }`,
          ],
        };
      }
      return { bodyLines: [`if self.${field} != ${lit} { self.${field} = ${lit}; }`] };
    }
    case "inc": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope && (decl.kind === "int" || decl.kind === "float")) {
        const initLit =
          decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}`;
        return {
          bodyLines: [`*self.${field}.entry(${scope.owned()}).or_insert(${initLit}) += ${lit};`],
        };
      }
      return { bodyLines: [`self.${field} += ${lit};`] };
    }
    case "dec": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope && (decl.kind === "int" || decl.kind === "float")) {
        const initLit =
          decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}`;
        return {
          bodyLines: [`*self.${field}.entry(${scope.owned()}).or_insert(${initLit}) -= ${lit};`],
        };
      }
      return { bodyLines: [`self.${field} -= ${lit};`] };
    }
    case "set_string": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      const strLit = escapeRustString(op.value);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; if self.${field}.get(&__k).map(String::as_str) != Some(${strLit}) { self.${field}.insert(__k, ${strLit}.to_string()); } }`,
          ],
        };
      }
      return {
        bodyLines: [`if self.${field} != ${strLit} { self.${field} = ${strLit}.to_string(); }`],
      };
    }
    case "clear_string": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; if self.${field}.get(&__k).is_none_or(|s| !s.is_empty()) { self.${field}.insert(__k, String::new()); } }`,
          ],
        };
      }
      return { bodyLines: [`if !self.${field}.is_empty() { self.${field}.clear(); }`] };
    }
    case "cycle_string": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (op.options.length === 0) {
        throw new StaticEvalError(`cycle_string on "${field}" requires at least one option.`);
      }
      const list = op.options.map(escapeRustString).join(", ");
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope && decl.kind === "string") {
        return {
          bodyLines: [
            "{",
            `    let options: &[&str] = &[${list}];`,
            `    let __entry = ${emitEntryOrInitString(field, scope.owned(), decl.initial)};`,
            "    let next_idx = options.iter().position(|&s| s == __entry.as_str()).map_or(0, |i| (i + 1) % options.len());",
            "    *__entry = options[next_idx].to_string();",
            "}",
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
      const decl = cb.getDecl(field);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope && decl.kind === "string_list") {
        return {
          bodyLines: [
            `${emitEntryOrInitList(field, scope.owned(), decl.initial)}.push(${escapeRustString(op.value)}.to_string());`,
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
      const destDecl = cb.getDecl(field);
      const srcDecl = cb.getDecl(sourceField);
      const destScope =
        destDecl.kind === "string_list"
          ? resolveOpScopeKey(destDecl, op.index_var, op.key_expr, cb)
          : undefined;
      const srcScope =
        srcDecl.kind === "string"
          ? resolveOpScopeKey(srcDecl, op.source_index_var, op.source_key_expr, cb)
          : undefined;

      if (!destScope && !srcScope) {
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

      const srcReadExpr =
        srcScope && srcDecl.kind === "string"
          ? `self.${sourceField}.get(${srcScope.ref()}).map(|s| s.as_str()).unwrap_or(${escapeRustString(srcDecl.initial)})`
          : `self.${sourceField}.as_str()`;
      const pushTarget = (valIdent: string): string =>
        destScope && destDecl.kind === "string_list"
          ? `${emitEntryOrInitList(field, destScope.owned(), destDecl.initial)}.push(${valIdent});`
          : `self.${field}.push(${valIdent});`;

      const lines: string[] = ["{"];
      if (op.trim) {
        lines.push(`    let __src = ${srcReadExpr};`);
        lines.push("    let trimmed = __src.trim();");
        if (op.skip_empty) {
          lines.push("    if !trimmed.is_empty() {");
          lines.push("        let __val = trimmed.to_string();");
          lines.push(`        ${pushTarget("__val")}`);
          lines.push("    }");
        } else {
          lines.push("    let __val = trimmed.to_string();");
          lines.push(`    ${pushTarget("__val")}`);
        }
      } else {
        lines.push(`    let __val = ${srcReadExpr}.to_string();`);
        lines.push(`    ${pushTarget("__val")}`);
      }
      lines.push("}");
      return { bodyLines: lines };
    }
    case "clear_list": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; if self.${field}.get(&__k).is_none_or(|v| !v.is_empty()) { self.${field}.insert(__k, Vec::new()); } }`,
          ],
        };
      }
      return { bodyLines: [`if !self.${field}.is_empty() { self.${field}.clear(); }`] };
    }
    case "remove_at": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const itemIdxExpr =
        op.index_var !== undefined
          ? cb.resolveIndexParam(op.index_var)
          : op.index_literal !== undefined
            ? `${Math.max(0, Math.trunc(op.index_literal))}`
            : op.index_expr !== undefined
              ? op.index_expr.kind === "literal_number"
                ? `${Math.max(0, Math.trunc(op.index_expr.value))}`
                : cb.nextExprParam()
              : undefined;
      if (itemIdxExpr === undefined) {
        throw new StaticEvalError(
          `removeAt() on "${field}" requires a literal index, loop index variable, or numeric expression.`,
        );
      }
      const scope = resolveOpScopeKey(decl, op.scope_index_var, op.key_expr, cb);
      if (scope && (decl.kind === "string_list" || decl.kind === "struct_list")) {
        const entryExpr =
          decl.kind === "struct_list"
            ? `self.${field}.entry(${scope.owned()}).or_insert_with(|| ${emitStructListInitExpr(decl.struct_name, decl.fields, decl.initial)})`
            : emitEntryOrInitList(field, scope.owned(), decl.initial);
        const boundsCond =
          itemIdxExpr === "0" ? "!__entry.is_empty()" : `${itemIdxExpr} < __entry.len()`;
        return {
          bodyLines: [
            "{",
            `    let __entry = ${entryExpr};`,
            `    if ${boundsCond} {`,
            `        __entry.remove(${itemIdxExpr});`,
            "    }",
            "}",
          ],
        };
      }
      const boundsCond =
        itemIdxExpr === "0" ? `!self.${field}.is_empty()` : `${itemIdxExpr} < self.${field}.len()`;
      return {
        bodyLines: [
          `if ${boundsCond} {`,
          `    self.${field}.remove(${itemIdxExpr});`,
          "}",
        ],
      };
    }
    case "set_expr": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const valParam = cb.nextExprParam();
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; if self.${field}.get(&__k) != Some(&${valParam}) { self.${field}.insert(__k, ${valParam}); } }`,
          ],
        };
      }
      return { bodyLines: [`if self.${field} != ${valParam} { self.${field} = ${valParam}; }`] };
    }
    case "set_struct": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct") {
        throw new StaticEvalError(`set_struct requires a struct state field, got "${decl.kind}".`);
      }
      const isStatic = isStaticStructFieldExpr(op.value, "struct", decl.fields);
      const valCode = isStatic
        ? emitStaticStructFieldExpr(op.value, "struct", decl.struct_name, decl.fields)
        : cb.nextExprParam();
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; let __next = ${valCode}; if self.${field}.get(&__k) != Some(&__next) { self.${field}.insert(__k, __next); } }`,
          ],
        };
      }
      if (!isStatic) {
        return { bodyLines: [`if self.${field} != ${valCode} { self.${field} = ${valCode}; }`] };
      }
      return { bodyLines: [`if self.${field} != (${valCode}) { self.${field} = ${valCode}; }`] };
    }
    case "set_struct_field": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct") {
        throw new StaticEvalError(`set_struct_field requires a struct state field, got "${decl.kind}".`);
      }
      const resolved = resolveStructFieldPath(
        decl.fields,
        op.field_path ?? op.struct_field,
        `set_struct_field on "${field}"`,
      );
      const isStatic = isStaticStructFieldExpr(
        op.value,
        resolved.field.kind,
        resolved.field.struct_fields,
      );
      const valCode = isStatic
        ? emitStaticStructFieldExpr(
            op.value,
            resolved.field.kind,
            resolved.field.struct_name,
            resolved.field.struct_fields,
          )
        : cb.nextExprParam();
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        const initExpr = emitStructInitExpr(decl.struct_name, decl.fields, decl.initial);
        if (resolved.field.kind === "bool" && op.value.kind === "literal_bool") {
          const cond = op.value.value
            ? `!__entry.${resolved.dottedRustPath}`
            : `__entry.${resolved.dottedRustPath}`;
          return {
            bodyLines: [
              `{ let __entry = self.${field}.entry(${scope.owned()}).or_insert_with(|| ${initExpr}); if ${cond} { __entry.${resolved.dottedRustPath} = ${op.value.value}; } }`,
            ],
          };
        }
        if (resolved.field.kind === "string" && op.value.kind === "literal_string") {
          return {
            bodyLines: [
              `{ let __entry = self.${field}.entry(${scope.owned()}).or_insert_with(|| ${initExpr}); if __entry.${resolved.dottedRustPath} != ${escapeRustString(op.value.value)} { __entry.${resolved.dottedRustPath} = ${valCode}; } }`,
            ],
          };
        }
        return {
          bodyLines: [
            `{ let __entry = self.${field}.entry(${scope.owned()}).or_insert_with(|| ${initExpr}); let __next = ${valCode}; if __entry.${resolved.dottedRustPath} != __next { __entry.${resolved.dottedRustPath} = __next; } }`,
          ],
        };
      }
      if (resolved.field.kind === "bool" && op.value.kind === "literal_bool") {
        const cond = op.value.value
          ? `!self.${field}.${resolved.dottedRustPath}`
          : `self.${field}.${resolved.dottedRustPath}`;
        return {
          bodyLines: [`if ${cond} { self.${field}.${resolved.dottedRustPath} = ${op.value.value}; }`],
        };
      }
      if (resolved.field.kind === "string" && op.value.kind === "literal_string") {
        return {
          bodyLines: [
            `if self.${field}.${resolved.dottedRustPath} != ${escapeRustString(op.value.value)} { self.${field}.${resolved.dottedRustPath} = ${valCode}; }`,
          ],
        };
      }
      if (resolved.field.kind === "string_list" && op.value.kind === "literal_string_list") {
        if (op.value.values.length === 0) {
          return {
            bodyLines: [
              `if !self.${field}.${resolved.dottedRustPath}.is_empty() { self.${field}.${resolved.dottedRustPath} = ${valCode}; }`,
            ],
          };
        }
        const sliceLit = `[${op.value.values.map(escapeRustString).join(", ")}]`;
        return {
          bodyLines: [
            `if self.${field}.${resolved.dottedRustPath}.as_slice() != ${sliceLit} { self.${field}.${resolved.dottedRustPath} = ${valCode}; }`,
          ],
        };
      }
      if (!isStatic || resolved.field.kind === "bool" || resolved.field.kind === "int" || resolved.field.kind === "float") {
        return {
          bodyLines: [
            `if self.${field}.${resolved.dottedRustPath} != ${valCode} { self.${field}.${resolved.dottedRustPath} = ${valCode}; }`,
          ],
        };
      }
      return {
        bodyLines: [
          `if self.${field}.${resolved.dottedRustPath} != (${valCode}) { self.${field}.${resolved.dottedRustPath} = ${valCode}; }`,
        ],
      };
    }
    case "toggle_struct_field": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct") {
        throw new StaticEvalError(
          `toggle_struct_field requires a struct state field, got "${decl.kind}".`,
        );
      }
      const resolved = resolveStructFieldPath(
        decl.fields,
        op.field_path ?? op.struct_field,
        `toggle_struct_field on "${field}"`,
      );
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        const initExpr = emitStructInitExpr(decl.struct_name, decl.fields, decl.initial);
        return {
          bodyLines: [
            "{",
            `    let __entry = self.${field}.entry(${scope.owned()}).or_insert_with(|| ${initExpr});`,
            `    __entry.${resolved.dottedRustPath} = !__entry.${resolved.dottedRustPath};`,
            "}",
          ],
        };
      }
      return {
        bodyLines: [
          `self.${field}.${resolved.dottedRustPath} = !self.${field}.${resolved.dottedRustPath};`,
        ],
      };
    }
    case "reset_struct": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct") {
        throw new StaticEvalError(`reset_struct requires a struct state field, got "${decl.kind}".`);
      }
      const initExpr = emitStructInitExpr(decl.struct_name, decl.fields, decl.initial);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; let __next = ${initExpr}; if self.${field}.get(&__k) != Some(&__next) { self.${field}.insert(__k, __next); } }`,
          ],
        };
      }
      return { bodyLines: [`if self.${field} != (${initExpr}) { self.${field} = ${initExpr}; }`] };
    }
    case "push_struct": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct_list") {
        throw new StaticEvalError(
          `push_struct requires a struct_list state field, got "${decl.kind}".`,
        );
      }
      const structIdent = assertIdent(decl.struct_name, "struct");
      const assigns = decl.fields.map((f) => {
        const rustField = assertIdent(toSnakeCase(f.rust_name), "struct field");
        const valExpr =
          Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
            ? op.fields[f.rust_name]
            : op.fields[f.name];
        if (!valExpr) {
          throw new StaticEvalError(
            `push_struct on "${field}" is missing field "${f.rust_name}".`,
          );
        }
        const valCode = isStaticStructFieldExpr(valExpr, f.kind, f.struct_fields)
          ? emitStaticStructFieldExpr(valExpr, f.kind, f.struct_name, f.struct_fields)
          : cb.nextExprParam();
        return `${rustField}: ${valCode}`;
      });
      const itemExpr = `${structIdent} { ${assigns.join(", ")} }`;
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        const initList = emitStructListInitExpr(decl.struct_name, decl.fields, decl.initial);
        return {
          bodyLines: [
            `self.${field}.entry(${scope.owned()}).or_insert_with(|| ${initList}).push(${itemExpr});`,
          ],
        };
      }
      return { bodyLines: [`self.${field}.push(${itemExpr});`] };
    }
    case "update_struct_at": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct_list") {
        throw new StaticEvalError(
          `update_struct_at requires a struct_list state field, got "${decl.kind}".`,
        );
      }
      const idxCode =
        op.index.kind === "literal_number"
          ? `${Math.max(0, Math.trunc(op.index.value))}`
          : cb.nextExprParam();
      const patchLines: string[] = [];
      for (const f of decl.fields) {
        const valExpr =
          Object.prototype.hasOwnProperty.call(op.fields, f.rust_name)
            ? op.fields[f.rust_name]
            : op.fields[f.name];
        if (!valExpr) continue;
        const rustField = assertIdent(toSnakeCase(f.rust_name), "struct field");
        const valCode = isStaticStructFieldExpr(valExpr, f.kind, f.struct_fields)
          ? emitStaticStructFieldExpr(valExpr, f.kind, f.struct_name, f.struct_fields)
          : cb.nextExprParam();
        patchLines.push(`target.${rustField} = ${valCode};`);
      }
      for (const nf of op.nested_fields ?? []) {
        const resolved = resolveStructFieldPath(
          decl.fields,
          nf.field_path ?? nf.struct_field,
          `update_struct_at on "${field}"`,
        );
        const valCode = isStaticStructFieldExpr(
          nf.value,
          resolved.field.kind,
          resolved.field.struct_fields,
        )
          ? emitStaticStructFieldExpr(
              nf.value,
              resolved.field.kind,
              resolved.field.struct_name,
              resolved.field.struct_fields,
            )
          : cb.nextExprParam();
        patchLines.push(`target.${resolved.dottedRustPath} = ${valCode};`);
      }
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        const initList = emitStructListInitExpr(decl.struct_name, decl.fields, decl.initial);
        return {
          bodyLines: [
            "{",
            `    let __entry = self.${field}.entry(${scope.owned()}).or_insert_with(|| ${initList});`,
            `    if let Some(target) = __entry.get_mut(${idxCode}) {`,
            ...patchLines.map((l) => `        ${l}`),
            "    }",
            "}",
          ],
        };
      }
      return {
        bodyLines: [
          `if let Some(target) = self.${field}.get_mut(${idxCode}) {`,
          ...patchLines.map((l) => `    ${l}`),
          "}",
        ],
      };
    }
    case "toggle_struct_at": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct_list") {
        throw new StaticEvalError(
          `toggle_struct_at requires a struct_list state field, got "${decl.kind}".`,
        );
      }
      const resolved = resolveStructFieldPath(
        decl.fields,
        op.field_path ?? op.struct_field,
        `toggle_struct_at on "${field}"`,
      );
      const idxCode =
        op.index.kind === "literal_number"
          ? `${Math.max(0, Math.trunc(op.index.value))}`
          : cb.nextExprParam();
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        const initList = emitStructListInitExpr(decl.struct_name, decl.fields, decl.initial);
        return {
          bodyLines: [
            "{",
            `    let __entry = self.${field}.entry(${scope.owned()}).or_insert_with(|| ${initList});`,
            `    if let Some(target) = __entry.get_mut(${idxCode}) {`,
            `        target.${resolved.dottedRustPath} = !target.${resolved.dottedRustPath};`,
            "    }",
            "}",
          ],
        };
      }
      return {
        bodyLines: [
          `if let Some(target) = self.${field}.get_mut(${idxCode}) {`,
          `    target.${resolved.dottedRustPath} = !target.${resolved.dottedRustPath};`,
          "}",
        ],
      };
    }
    case "reset_struct_list": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct_list") {
        throw new StaticEvalError(
          `reset_struct_list requires a struct_list state field, got "${decl.kind}".`,
        );
      }
      const initList = emitStructListInitExpr(decl.struct_name, decl.fields, decl.initial);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return {
          bodyLines: [
            `{ let __k = ${scope.owned()}; let __next = ${initList}; if self.${field}.get(&__k) != Some(&__next) { self.${field}.insert(__k, __next); } }`,
          ],
        };
      }
      return {
        bodyLines: [
          `{ let __next = ${initList}; if self.${field} != __next { self.${field} = __next; } }`,
        ],
      };
    }
    case "clipboard_write": {
      cb.markAsync();
      const valExpr = cb.emitEffectArgAsString(op.value);
      return {
        bodyLines: [],
        taskExpr: `{ let __draki_clip_val: String = ${valExpr}; if let Some(__hub) = draki_runtime::mock_io::global_hub() { __hub.clipboard_write(&__draki_clip_val); iced::Task::none() } else { iced::clipboard::write(__draki_clip_val) } }`,
      };
    }
    case "clipboard_read": {
      cb.markAsync();
      const targetField = assertIdent(op.target_field, "state field");
      const decl = cb.getDecl(targetField);
      const variant = cb.ensureClipboardReadVariant(targetField);
      if (isDeclScopedByKey(decl) && op.target_key_expr) {
        const keyOwned = cb.resolveKeyParamOwned(op.target_key_expr);
        return {
          bodyLines: [],
          taskExpr: `{ let __draki_clip_key = ${keyOwned}; if let Some(__hub) = draki_runtime::mock_io::global_hub() { let __v = __hub.clipboard_read(); iced::Task::done(${cb.messageType}::${variant}(__draki_clip_key, if __v.is_empty() { None } else { Some(__v) })) } else { iced::clipboard::read().map(move |v| ${cb.messageType}::${variant}(__draki_clip_key.clone(), v)) } }`,
        };
      }
      if (isDeclScopedByIndex(decl) && op.target_index_var) {
        const idxVal = cb.resolveIndexParam(op.target_index_var);
        return {
          bodyLines: [],
          taskExpr: `{ if let Some(__hub) = draki_runtime::mock_io::global_hub() { let __v = __hub.clipboard_read(); iced::Task::done(${cb.messageType}::${variant}(${idxVal}, if __v.is_empty() { None } else { Some(__v) })) } else { iced::clipboard::read().map(move |v| ${cb.messageType}::${variant}(${idxVal}, v)) } }`,
        };
      }
      return {
        bodyLines: [],
        taskExpr: `{ if let Some(__hub) = draki_runtime::mock_io::global_hub() { let __v = __hub.clipboard_read(); iced::Task::done(${cb.messageType}::${variant}(if __v.is_empty() { None } else { Some(__v) })) } else { iced::clipboard::read().map(${cb.messageType}::${variant}) } }`,
      };
    }
    case "widget_focus": {
      cb.markAsync();
      return {
        bodyLines: [],
        taskExpr: `iced::widget::operation::focus(iced::widget::Id::new(${escapeRustString(op.target_id)}))`,
      };
    }
    case "widget_focus_next": {
      cb.markAsync();
      return {
        bodyLines: [],
        taskExpr: "iced::widget::operation::focus_next()",
      };
    }
    case "widget_focus_previous": {
      cb.markAsync();
      return {
        bodyLines: [],
        taskExpr: "iced::widget::operation::focus_previous()",
      };
    }
    case "widget_blur": {
      cb.markAsync();
      return {
        bodyLines: [],
        taskExpr:
          'iced::widget::operation::focus(iced::widget::Id::new("\\0__draki_unfocus_all__\\0"))',
      };
    }
    case "widget_snap_to_end": {
      cb.markAsync();
      return {
        bodyLines: [],
        taskExpr: `iced::widget::operation::snap_to_end(iced::widget::Id::new(${escapeRustString(op.target_id)}))`,
      };
    }
    case "plugin_effect": {
      cb.markAsync();
      const payloadExpr = emitPluginPayloadExpr(op, cb);
      const eventExpr = `draki_runtime::PluginEvent::new(${escapeRustString(op.plugin)}, ${escapeRustString(op.command)}, ${payloadExpr})`;
      if (op.target_field) {
        const targetField = assertIdent(op.target_field, "state field");
        const decl = cb.getDecl(targetField);
        const resultVariant = cb.ensurePluginResultVariant(targetField);
        if (isDeclScopedByKey(decl) && op.target_key_expr) {
          const dispatchVariant = cb.ensurePluginDispatchKeyVariant();
          const keyOwned = cb.resolveKeyParamOwned(op.target_key_expr);
          return {
            bodyLines: [],
            taskExpr: `iced::Task::done(${cb.messageType}::${dispatchVariant}(${eventExpr}, ${keyOwned}, ${cb.messageType}::${resultVariant}))`,
          };
        }
        if (isDeclScopedByIndex(decl) && op.target_index_var) {
          const dispatchVariant = cb.ensurePluginDispatchIdxVariant();
          const idxVal = cb.resolveIndexParam(op.target_index_var);
          return {
            bodyLines: [],
            taskExpr: `iced::Task::done(${cb.messageType}::${dispatchVariant}(${eventExpr}, ${idxVal}, ${cb.messageType}::${resultVariant}))`,
          };
        }
        const dispatchVariant = cb.ensurePluginDispatchVariant();
        return {
          bodyLines: [],
          taskExpr: `iced::Task::done(${cb.messageType}::${dispatchVariant}(${eventExpr}, Some(${cb.messageType}::${resultVariant})))`,
        };
      }
      const dispatchVariant = cb.ensurePluginDispatchVariant();
      return {
        bodyLines: [],
        taskExpr: `iced::Task::done(${cb.messageType}::${dispatchVariant}(${eventExpr}, None))`,
      };
    }
  }
}

export function preferredActionVariantName(
  ops: readonly LocalStateOp[],
  fallbackIdx: number,
): string {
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
      case "set_struct_field": return sanitizeVariantSeed(`Set_${only.field}_${only.struct_field}`);
      case "toggle_struct_field":
      case "toggle_struct_at": return sanitizeVariantSeed(`Toggle_${only.field}_${only.struct_field}`);
      case "reset_struct":
      case "reset_struct_list": return sanitizeVariantSeed(`Reset_${only.field}`);
      case "update_struct_at": return sanitizeVariantSeed(`Update_${only.field}`);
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
