import {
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

export { escapeRustString, formatFloat };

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

export function sanitizeVariantSeed(raw: string): string {
  return raw.replace(/[^A-Za-z0-9]+/g, "_");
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

function emitI18nJsonValueExpr(
  arg: EffectArgExpr,
  hint: I18nArgHint | undefined,
  cb: OpEmitCallbacks,
): { expr: string; nativeTypeMatchesHint: boolean } {
  if (hint === "str") {
    return {
      expr: `super::__draki_json_string(${emitEffectArgAsStrRef(arg, cb)})`,
      nativeTypeMatchesHint: true,
    };
  }
  if (hint === "bool") {
    if (arg.kind === "boolean") {
      return { expr: String(arg.value), nativeTypeMatchesHint: true };
    }
    if (arg.kind === "state") {
      const field = assertIdent(arg.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind === "bool") {
        return {
          expr: emitStateScalarAccess(field, decl, arg.index_var, arg.key_expr, cb),
          nativeTypeMatchesHint: true,
        };
      }
    }
    return {
      expr: `super::__draki_json_string(${emitEffectArgAsStrRef(arg, cb)})`,
      nativeTypeMatchesHint: false,
    };
  }
  if (hint === "num" || hint === "int" || hint === "float") {
    if (arg.kind === "number") {
      return { expr: emitJsonNumberLiteralExpr(arg.value), nativeTypeMatchesHint: true };
    }
    if (arg.kind === "state") {
      const field = assertIdent(arg.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind === "int") {
        return {
          expr: emitStateScalarAccess(field, decl, arg.index_var, arg.key_expr, cb),
          nativeTypeMatchesHint: true,
        };
      }
      if (decl.kind === "float") {
        const acc = emitStateScalarAccess(field, decl, arg.index_var, arg.key_expr, cb);
        return {
          expr: `if ${acc}.is_finite() { ${acc}.to_string() } else { super::__draki_json_string(&${acc}.to_string()) }`,
          nativeTypeMatchesHint: true,
        };
      }
    }
    return {
      expr: `super::__draki_json_string(${emitEffectArgAsStrRef(arg, cb)})`,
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
    const decl = cb.getDecl(field);
    if (decl.kind === "bool" || decl.kind === "int") {
      return {
        expr: emitStateScalarAccess(field, decl, arg.index_var, arg.key_expr, cb),
        nativeTypeMatchesHint: true,
      };
    }
    if (decl.kind === "float") {
      const acc = emitStateScalarAccess(field, decl, arg.index_var, arg.key_expr, cb);
      return {
        expr: `if ${acc}.is_finite() { ${acc}.to_string() } else { super::__draki_json_string(&${acc}.to_string()) }`,
        nativeTypeMatchesHint: true,
      };
    }
  }
  return {
    expr: `super::__draki_json_string(${emitEffectArgAsStrRef(arg, cb)})`,
    nativeTypeMatchesHint: true,
  };
}

function emitI18nPayloadExpr(
  op: Extract<LocalStateOp, { op: "plugin_effect" }>,
  cb: OpEmitCallbacks,
): string | null {
  if (op.command === "set_locale" && op.args.length >= 1) {
    return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}))`;
  }
  if (op.command === "clear_overrides") {
    if (op.args.length === 0) return '"{}".to_string()';
    return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}))`;
  }
  if (op.command === "load_json" && op.args.length >= 2) {
    return `format!("{{\\"locale\\":{},\\"json\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}))`;
  }
  if (op.command === "load_file" && op.args.length >= 2) {
    return `format!("{{\\"locale\\":{},\\"path\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}))`;
  }
  if (op.command === "set_override" && op.args.length >= 3) {
    return `format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[2]!, cb)}))`;
  }
  if (op.command === "remove_override" && op.args.length >= 2) {
    return `format!("{{\\"locale\\":{},\\"key\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}))`;
  }
  if (op.command === "resolve" && op.args.length >= 1 && (op.args.length - 1) % 2 === 0) {
    const keyExpr = `super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)})`;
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
        const val = emitI18nJsonValueExpr(valArg, parsedKey.hint, cb);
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
        const val = emitI18nJsonValueExpr(valArg, undefined, cb);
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
      fmtArgs.push(`super::__draki_json_string(${emitEffectArgAsStrRef(pair.keyArg, cb)})`);
      fmtArgs.push(pair.val.expr);
    }
    const fmt = `{{"key":{},"args":[${entries.join(",")}]}}`;
    return `format!(${escapeRustString(fmt)}, ${fmtArgs.join(", ")})`;
  }
  return null;
}

function emitPluginPayloadExpr(
  op: Extract<LocalStateOp, { op: "plugin_effect" }>,
  cb: OpEmitCallbacks,
): string {
  if (op.plugin === "i18n") {
    const i18nExpr = emitI18nPayloadExpr(op, cb);
    if (i18nExpr !== null) return i18nExpr;
  }
  if (op.plugin === "notification" && op.command === "send") {
    if (op.args.length === 0) return '"{}".to_string()';
    if (op.args.length === 1) {
      return `format!("{{\\"title\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}))`;
    }
    return `format!("{{\\"title\\":{},\\"body\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}))`;
  }
  if (op.plugin === "dialog" && op.args.length === 0) {
    return '"{}".to_string()';
  }
  if (op.plugin === "multi-window") {
    if (op.command === "open" && op.args.length >= 9) {
      return `format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[2]!, cb)}), ${cb.emitEffectArgExpr(op.args[3]!)}, ${cb.emitEffectArgExpr(op.args[4]!)}, ${cb.emitEffectArgExpr(op.args[5]!)}, ${cb.emitEffectArgExpr(op.args[6]!)}, ${cb.emitEffectArgExpr(op.args[7]!)}, ${cb.emitEffectArgExpr(op.args[8]!)})`;
    }
    if ((op.command === "close" || op.command === "focus") && op.args.length >= 1) {
      return `format!("{{\\"label\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}))`;
    }
    if (op.command === "navigate" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"route\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}))`;
    }
    if (op.command === "set_title" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"title\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}))`;
    }
    if (op.command === "set_size" && op.args.length >= 3) {
      return `format!("{{\\"label\\":{},\\"width\\":{},\\"height\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), ${cb.emitEffectArgExpr(op.args[1]!)}, ${cb.emitEffectArgExpr(op.args[2]!)})`;
    }
    if (op.command === "set_position" && op.args.length >= 3) {
      return `format!("{{\\"label\\":{},\\"x\\":{},\\"y\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), ${cb.emitEffectArgExpr(op.args[1]!)}, ${cb.emitEffectArgExpr(op.args[2]!)})`;
    }
    if (op.command === "set_visible" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), ${cb.emitEffectArgExpr(op.args[1]!)})`;
    }
    if (op.command === "set_always_on_top" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), ${cb.emitEffectArgExpr(op.args[1]!)})`;
    }
    if (op.command === "broadcast" && op.args.length >= 3) {
      return `format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[2]!, cb)}))`;
    }
    if (op.command === "send_message" && op.args.length >= 4) {
      return `format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${emitEffectArgAsStrRef(op.args[0]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[1]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[2]!, cb)}), super::__draki_json_string(${emitEffectArgAsStrRef(op.args[3]!, cb)}))`;
    }
  }
  if (op.args.length === 0) return "String::new()";
  if (op.args.length === 1) return cb.emitEffectArgAsString(op.args[0]!);
  return `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((a) => emitEffectArgForFormat(a, cb)).join(", ")})`;
}

export interface OpEmitCallbacks {
  getDecl(field: string): LocalStateDecl;
  emitEffectArgExpr(arg: EffectArgExpr): string;
  emitEffectArgAsString(arg: EffectArgExpr): string;
  ensureClipboardReadVariant(targetField: string): string;
  ensurePluginResultVariant(targetField: string): string;
  ensurePluginDispatchVariant(): string;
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
        return { bodyLines: [`self.${field}.insert(${scope.owned()}, ${op.value});`] };
      }
      return { bodyLines: [`self.${field} = ${op.value};`] };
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
        return { bodyLines: [`self.${field}.insert(${scope.owned()}, ${lit});`] };
      }
      return { bodyLines: [`self.${field} = ${lit};`] };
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
      if (scope) {
        return {
          bodyLines: [
            `self.${field}.insert(${scope.owned()}, ${escapeRustString(op.value)}.to_string());`,
          ],
        };
      }
      return { bodyLines: [`self.${field} = ${escapeRustString(op.value)}.to_string();`] };
    }
    case "clear_string": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return { bodyLines: [`self.${field}.insert(${scope.owned()}, String::new());`] };
      }
      return { bodyLines: [`self.${field}.clear();`] };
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
        return { bodyLines: [`self.${field}.insert(${scope.owned()}, Vec::new());`] };
      }
      return { bodyLines: [`self.${field}.clear();`] };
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
        return { bodyLines: [`self.${field}.insert(${scope.owned()}, ${valParam});`] };
      }
      return { bodyLines: [`self.${field} = ${valParam};`] };
    }
    case "set_struct": {
      const field = assertIdent(op.field, "state field");
      const decl = cb.getDecl(field);
      if (decl.kind !== "struct") {
        throw new StaticEvalError(`set_struct requires a struct state field, got "${decl.kind}".`);
      }
      const valCode = isStaticStructFieldExpr(op.value, "struct", decl.fields)
        ? emitStaticStructFieldExpr(op.value, "struct", decl.struct_name, decl.fields)
        : cb.nextExprParam();
      const scope = resolveOpScopeKey(decl, op.index_var, op.key_expr, cb);
      if (scope) {
        return { bodyLines: [`self.${field}.insert(${scope.owned()}, ${valCode});`] };
      }
      return { bodyLines: [`self.${field} = ${valCode};`] };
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
      const valCode = isStaticStructFieldExpr(
        op.value,
        resolved.field.kind,
        resolved.field.struct_fields,
      )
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
        return {
          bodyLines: [
            `self.${field}.entry(${scope.owned()}).or_insert_with(|| ${initExpr}).${resolved.dottedRustPath} = ${valCode};`,
          ],
        };
      }
      return { bodyLines: [`self.${field}.${resolved.dottedRustPath} = ${valCode};`] };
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
        return { bodyLines: [`self.${field}.insert(${scope.owned()}, ${initExpr});`] };
      }
      return { bodyLines: [`self.${field} = ${initExpr};`] };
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
        return { bodyLines: [`self.${field}.insert(${scope.owned()}, ${initList});`] };
      }
      return { bodyLines: [`self.${field} = ${initList};`] };
    }
    case "clipboard_write": {
      cb.markAsync();
      return {
        bodyLines: [],
        taskExpr: `iced::clipboard::write(${cb.emitEffectArgAsString(op.value)})`,
      };
    }
    case "clipboard_read": {
      cb.markAsync();
      const targetField = assertIdent(op.target_field, "state field");
      const variant = cb.ensureClipboardReadVariant(targetField);
      return {
        bodyLines: [],
        taskExpr: `iced::clipboard::read().map(${cb.messageType}::${variant})`,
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
    case "widget_snap_to_end": {
      cb.markAsync();
      return {
        bodyLines: [],
        taskExpr: `iced::widget::operation::snap_to_end(iced::widget::Id::new(${escapeRustString(op.target_id)}))`,
      };
    }
    case "plugin_effect": {
      cb.markAsync();
      const dispatchVariant = cb.ensurePluginDispatchVariant();
      const onResultExpr = op.target_field
        ? `Some(${cb.messageType}::${cb.ensurePluginResultVariant(assertIdent(op.target_field, "state field"))})`
        : "None";
      const payloadExpr = emitPluginPayloadExpr(op, cb);
      return {
        bodyLines: [],
        taskExpr: `iced::Task::done(${cb.messageType}::${dispatchVariant}(draki_runtime::PluginEvent::new(${escapeRustString(op.plugin)}, ${escapeRustString(op.command)}, ${payloadExpr}), ${onResultExpr}))`,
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
