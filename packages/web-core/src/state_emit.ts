import {
  StaticEvalError,
  toPascalCase,
  type EffectArgExpr,
  type LocalStateDecl,
  type LocalStateOp,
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
  setExprTypes?: readonly string[];
}

function isScopedDecl(decl: LocalStateDecl): boolean {
  return "scoped_by_index" in decl && decl.scoped_by_index === true;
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

function canonicalizeEffectArg(
  arg: EffectArgExpr,
  idxSlotMap: ReadonlyMap<string, string>,
): unknown {
  if (arg.kind === "state" && arg.index_var) {
    return { ...arg, index_var: idxSlotMap.get(arg.index_var) ?? arg.index_var };
  }
  return arg;
}

function canonicalizeOpsForKey(
  ops: readonly LocalStateOp[],
  idxSlotMap: ReadonlyMap<string, string>,
  setExprTypes: readonly string[],
): unknown[] {
  let valIdx = 0;
  return ops.map((op) => {
    switch (op.op) {
      case "set_expr": {
        const rustType = setExprTypes[valIdx++] ?? op.value_kind;
        return {
          op: "set_expr",
          field: op.field,
          value_kind: op.value_kind,
          rust_type: rustType,
          ...(op.index_var ? { index_var: idxSlotMap.get(op.index_var) ?? op.index_var } : {}),
        };
      }
      case "push_from":
        return {
          ...op,
          ...(op.index_var ? { index_var: idxSlotMap.get(op.index_var) ?? op.index_var } : {}),
          ...(op.source_index_var
            ? { source_index_var: idxSlotMap.get(op.source_index_var) ?? op.source_index_var }
            : {}),
        };
      case "remove_at":
        return {
          ...op,
          ...(op.index_var ? { index_var: idxSlotMap.get(op.index_var) ?? op.index_var } : {}),
          ...(op.scope_index_var
            ? { scope_index_var: idxSlotMap.get(op.scope_index_var) ?? op.scope_index_var }
            : {}),
        };
      case "clipboard_write":
        return {
          op: "clipboard_write",
          value: canonicalizeEffectArg(op.value, idxSlotMap),
        };
      case "plugin_effect":
        return {
          ...op,
          args: op.args.map((a) => canonicalizeEffectArg(a, idxSlotMap)),
        };
      default:
        return "index_var" in op && op.index_var
          ? { ...op, index_var: idxSlotMap.get(op.index_var) ?? op.index_var }
          : op;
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
      case "set_expr": return sanitizeVariantSeed(`Set_${only.field}`);
      case "push_literal":
      case "push_from": return sanitizeVariantSeed(`Push_${only.field}`);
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

  private emitEffectArgExpr(
    arg: EffectArgExpr,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
  ): string {
    switch (arg.kind) {
      case "string":
      case "param":
      case "route_pathname":
        return `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap)})`;
      case "number":
        return Number.isFinite(arg.value) ? emitJsonNumberLiteralExpr(arg.value) : `"null"`;
      case "boolean":
        return String(arg.value);
      case "state": {
        const field = assertIdent(arg.field, "state field");
        const decl = this.getDecl(field);
        if (isScopedDecl(decl)) {
          const idxParam = this.resolveScopedIdxParam(field, arg.index_var, idxSlotMap);
          if (decl.kind === "bool") {
            return `self.${field}.get(&${idxParam}).copied().unwrap_or(${decl.initial})`;
          }
          if (decl.kind === "int") {
            return `self.${field}.get(&${idxParam}).copied().unwrap_or(${Math.round(decl.initial)}i32)`;
          }
          if (decl.kind === "float") {
            return `{ let __v = self.${field}.get(&${idxParam}).copied().unwrap_or(${formatFloat(decl.initial)}); if __v.is_finite() { __v.to_string() } else { "null".to_string() } }`;
          }
          return `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap)})`;
        }
        if (decl.kind === "bool" || decl.kind === "int") {
          return `self.${field}`;
        }
        if (decl.kind === "float" || decl.kind === "pane_grid") {
          return `if self.${field}.is_finite() { self.${field}.to_string() } else { "null".to_string() }`;
        }
        return `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap)})`;
      }
    }
  }

  private emitEffectArgAsString(
    arg: EffectArgExpr,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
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
        if (isScopedDecl(decl)) {
          const idxParam = this.resolveScopedIdxParam(field, arg.index_var, idxSlotMap);
          switch (decl.kind) {
            case "string":
              return `self.${field}.get(&${idxParam}).cloned().unwrap_or_else(|| ${escapeRustString(decl.initial)}.to_string())`;
            case "string_list":
              return `self.${field}.get(&${idxParam}).map(|v| v.join(",")).unwrap_or_else(|| ${escapeRustString(decl.initial.join(","))}.to_string())`;
            case "bool":
              return `self.${field}.get(&${idxParam}).copied().unwrap_or(${decl.initial}).to_string()`;
            case "int":
              return `self.${field}.get(&${idxParam}).copied().unwrap_or(${Math.round(decl.initial)}i32).to_string()`;
            case "float":
              return `self.${field}.get(&${idxParam}).copied().unwrap_or(${formatFloat(decl.initial)}).to_string()`;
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
  ): string {
    if (arg.kind === "state") {
      const field = assertIdent(arg.field, "state field");
      const decl = this.getDecl(field);
      if (isScopedDecl(decl) && decl.kind === "string") {
        const idxParam = this.resolveScopedIdxParam(field, arg.index_var, idxSlotMap);
        return `self.${field}.get(&${idxParam}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)})`;
      }
    }
    const raw = this.emitEffectArgAsString(arg, idxSlotMap);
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
  ): { expr: string; nativeTypeMatchesHint: boolean } {
    const emitStateBool = (field: string, indexVar?: string): string => {
      const decl = this.getDecl(field);
      if (isScopedDecl(decl) && decl.kind === "bool") {
        const idxParam = this.resolveScopedIdxParam(field, indexVar, idxSlotMap);
        return `self.${field}.get(&${idxParam}).copied().unwrap_or(${decl.initial})`;
      }
      return `self.${field}`;
    };
    const emitStateInt = (field: string, indexVar?: string): string => {
      const decl = this.getDecl(field);
      if (isScopedDecl(decl) && decl.kind === "int") {
        const idxParam = this.resolveScopedIdxParam(field, indexVar, idxSlotMap);
        return `self.${field}.get(&${idxParam}).copied().unwrap_or(${Math.round(decl.initial)}i32)`;
      }
      return `self.${field}`;
    };
    const emitStateFloat = (field: string, indexVar?: string): string => {
      const decl = this.getDecl(field);
      if (isScopedDecl(decl) && decl.kind === "float") {
        const idxParam = this.resolveScopedIdxParam(field, indexVar, idxSlotMap);
        return `{ let __v = self.${field}.get(&${idxParam}).copied().unwrap_or(${formatFloat(decl.initial)}); if __v.is_finite() { __v.to_string() } else { super::__draki_json_string(&__v.to_string()) } }`;
      }
      return `if self.${field}.is_finite() { self.${field}.to_string() } else { super::__draki_json_string(&self.${field}.to_string()) }`;
    };

    if (hint === "str") {
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap)})`,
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
          return { expr: emitStateBool(field, arg.index_var), nativeTypeMatchesHint: true };
        }
      }
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap)})`,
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
          return { expr: emitStateInt(field, arg.index_var), nativeTypeMatchesHint: true };
        }
        if (decl.kind === "float") {
          return {
            expr: emitStateFloat(field, arg.index_var),
            nativeTypeMatchesHint: true,
          };
        }
      }
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap)})`,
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
        return { expr: emitStateBool(field, arg.index_var), nativeTypeMatchesHint: true };
      }
      if (decl.kind === "int") {
        return { expr: emitStateInt(field, arg.index_var), nativeTypeMatchesHint: true };
      }
      if (decl.kind === "float") {
        return {
          expr: emitStateFloat(field, arg.index_var),
          nativeTypeMatchesHint: true,
        };
      }
    }
    return {
      expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxSlotMap)})`,
      nativeTypeMatchesHint: true,
    };
  }

  private emitI18nPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
  ): string | null {
    if (op.command === "set_locale" && op.args.length >= 1) {
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}))`;
    }
    if (op.command === "clear_overrides") {
      if (op.args.length === 0) return '"{}".to_string()';
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}))`;
    }
    if (op.command === "load_json" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"json\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}))`;
    }
    if (op.command === "load_file" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"path\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}))`;
    }
    if (op.command === "set_override" && op.args.length >= 3) {
      return `format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, idxSlotMap)}))`;
    }
    if (op.command === "remove_override" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"key\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}))`;
    }
    if (op.command === "resolve" && op.args.length >= 1 && (op.args.length - 1) % 2 === 0) {
      const keyExpr = `super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)})`;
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
          const val = this.emitI18nJsonValueExpr(valArg, parsedKey.hint, idxSlotMap);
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
          const val = this.emitI18nJsonValueExpr(valArg, undefined, idxSlotMap);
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
        fmtArgs.push(`super::__draki_json_string(${this.emitEffectArgAsStrRef(pair.keyArg, idxSlotMap)})`);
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
  ): string | null {
    if (op.command === "open" && op.args.length >= 9) {
      return `format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, idxSlotMap)}), ${this.emitEffectArgExpr(op.args[3]!, idxSlotMap)}, ${this.emitEffectArgExpr(op.args[4]!, idxSlotMap)}, ${this.emitEffectArgExpr(op.args[5]!, idxSlotMap)}, ${this.emitEffectArgExpr(op.args[6]!, idxSlotMap)}, ${this.emitEffectArgExpr(op.args[7]!, idxSlotMap)}, ${this.emitEffectArgExpr(op.args[8]!, idxSlotMap)})`;
    }
    if ((op.command === "close" || op.command === "focus") && op.args.length >= 1) {
      return `format!("{{\\"label\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}))`;
    }
    if (op.command === "navigate" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"route\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}))`;
    }
    if (op.command === "set_title" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}))`;
    }
    if (op.command === "set_size" && op.args.length >= 3) {
      return `format!("{{\\"label\\":{},\\"width\\":{},\\"height\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), ${this.emitEffectArgExpr(op.args[1]!, idxSlotMap)}, ${this.emitEffectArgExpr(op.args[2]!, idxSlotMap)})`;
    }
    if (op.command === "set_position" && op.args.length >= 3) {
      return `format!("{{\\"label\\":{},\\"x\\":{},\\"y\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), ${this.emitEffectArgExpr(op.args[1]!, idxSlotMap)}, ${this.emitEffectArgExpr(op.args[2]!, idxSlotMap)})`;
    }
    if (op.command === "set_visible" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), ${this.emitEffectArgExpr(op.args[1]!, idxSlotMap)})`;
    }
    if (op.command === "set_always_on_top" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), ${this.emitEffectArgExpr(op.args[1]!, idxSlotMap)})`;
    }
    if (op.command === "broadcast" && op.args.length >= 3) {
      return `format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, idxSlotMap)}))`;
    }
    if (op.command === "send_message" && op.args.length >= 4) {
      return `format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[3]!, idxSlotMap)}))`;
    }
    return null;
  }

  private emitPluginPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    idxSlotMap: ReadonlyMap<string, string> = new Map(),
  ): string {
    if (op.plugin === "i18n") {
      const i18nExpr = this.emitI18nPayloadExpr(op, idxSlotMap);
      if (i18nExpr !== null) return i18nExpr;
    }
    if (op.plugin === "multi-window") {
      const mwExpr = this.emitMultiWindowPayloadExpr(op, idxSlotMap);
      if (mwExpr !== null) return mwExpr;
    }
    if (op.plugin === "notification" && op.command === "send") {
      if (op.args.length === 0) return '"{}".to_string()';
      if (op.args.length === 1) {
        return `format!("{{\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}))`;
      }
      return `format!("{{\\"title\\":{},\\"body\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxSlotMap)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxSlotMap)}))`;
    }
    if (op.plugin === "dialog" && op.args.length === 0) {
      return '"{}".to_string()';
    }
    if (op.args.length === 0) return "String::new()";
    if (op.args.length === 1) return this.emitEffectArgAsString(op.args[0]!, idxSlotMap);
    return `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((a) => this.emitEffectArgAsString(a, idxSlotMap)).join(", ")})`;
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
    valParam?: string,
  ): { bodyLines: string[]; effectExpr?: string } {
    switch (op.op) {
      case "set_bool": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (isScopedDecl(decl)) {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          return { bodyLines: [`self.${field}.insert(${idx}, ${op.value});`] };
        }
        return { bodyLines: [`self.${field} = ${op.value};`] };
      }
      case "toggle": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (isScopedDecl(decl) && decl.kind === "bool") {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${idx}).or_insert(${decl.initial});`,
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
        if (isScopedDecl(decl)) {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          return { bodyLines: [`self.${field}.insert(${idx}, ${lit});`] };
        }
        return { bodyLines: [`self.${field} = ${decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}`};`] };
      }
      case "inc": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        if (isScopedDecl(decl) && (decl.kind === "int" || decl.kind === "float")) {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          const initLit =
            decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}i32`;
          return {
            bodyLines: [`*self.${field}.entry(${idx}).or_insert(${initLit}) += ${lit};`],
          };
        }
        return { bodyLines: [`self.${field} += ${lit};`] };
      }
      case "dec": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        if (isScopedDecl(decl) && (decl.kind === "int" || decl.kind === "float")) {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          const initLit =
            decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}i32`;
          return {
            bodyLines: [`*self.${field}.entry(${idx}).or_insert(${initLit}) -= ${lit};`],
          };
        }
        return { bodyLines: [`self.${field} -= ${lit};`] };
      }
      case "set_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (isScopedDecl(decl)) {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          return {
            bodyLines: [`self.${field}.insert(${idx}, ${escapeRustString(op.value)}.to_string());`],
          };
        }
        return { bodyLines: [`self.${field} = ${escapeRustString(op.value)}.to_string();`] };
      }
      case "clear_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (isScopedDecl(decl)) {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          return { bodyLines: [`self.${field}.insert(${idx}, String::new());`] };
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
        if (isScopedDecl(decl) && decl.kind === "string") {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          return {
            bodyLines: [
              `let options: &[&str] = &[${list}];`,
              `let current = self.${field}.get(&${idx}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)});`,
              `let next_idx = options.iter().position(|&s| s == current).map_or(0, |i| (i + 1) % options.len());`,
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
      case "set_expr": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (!valParam) {
          throw new StaticEvalError(`Dynamic set_expr on "${field}" is missing a payload parameter.`);
        }
        if (isScopedDecl(decl)) {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          return { bodyLines: [`self.${field}.insert(${idx}, ${valParam});`] };
        }
        return { bodyLines: [`self.${field} = ${valParam};`] };
      }
      case "push_literal": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        if (isScopedDecl(decl) && decl.kind === "string_list") {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          const initOp = emitStringListOrInsertWith(decl.initial);
          return {
            bodyLines: [
              `self.${field}.entry(${idx}).${initOp}.push(${escapeRustString(op.value)}.to_string());`,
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
        const targetScoped = isScopedDecl(targetDecl) && targetDecl.kind === "string_list";
        const sourceScoped = isScopedDecl(sourceDecl) && sourceDecl.kind === "string";
        const targetIdx = targetScoped
          ? this.resolveScopedIdxParam(field, op.index_var, idxSlotMap)
          : undefined;
        const sourceIdx = sourceScoped
          ? this.resolveScopedIdxParam(sourceField, op.source_index_var, idxSlotMap)
          : undefined;
        const pushStmt = (valExpr: string) =>
          targetScoped && targetIdx && targetDecl.kind === "string_list"
            ? `self.${field}.entry(${targetIdx}).${emitStringListOrInsertWith(targetDecl.initial)}.push(${valExpr});`
            : `self.${field}.push(${valExpr});`;

        const lines: string[] = [];
        const srcExpr =
          sourceScoped && sourceIdx && sourceDecl.kind === "string"
            ? `self.${sourceField}.get(&${sourceIdx}).map(|s| s.as_str()).unwrap_or(${escapeRustString(sourceDecl.initial)})`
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
        if (isScopedDecl(decl)) {
          const idx = this.resolveScopedIdxParam(field, op.index_var, idxSlotMap);
          return { bodyLines: [`self.${field}.insert(${idx}, Vec::new());`] };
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
        } else {
          throw new StaticEvalError(
            `remove_at on "${field}" requires index_literal or index_var.`,
          );
        }
        if (isScopedDecl(decl) && decl.kind === "string_list") {
          const scopeIdx = this.resolveScopedIdxParam(field, op.scope_index_var, idxSlotMap);
          const initOp = emitStringListOrInsertWith(decl.initial);
          return {
            bodyLines: [
              `let __list = self.${field}.entry(${scopeIdx}).${initOp};`,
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
          effectExpr: `draki_web_core::WebEffect::ClipboardWrite(${this.emitEffectArgAsString(op.value, idxSlotMap)})`,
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
        const payloadExpr = this.emitPluginPayloadExpr(op, idxSlotMap);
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
    const setExprTypes = specs?.setExprTypes ?? [];
    const idxSlotMap = new Map<string, string>();
    const payloadParams: EmittedMsgPayloadParam[] = [];
    for (let i = 0; i < indexVars.length; i++) {
      const slot = `__idx_${i}`;
      idxSlotMap.set(indexVars[i]!, slot);
      payloadParams.push({ name: slot, type: "usize" });
    }
    for (let j = 0; j < setExprTypes.length; j++) {
      payloadParams.push({ name: `__val_${j}`, type: setExprTypes[j]! });
    }

    const key = `action:${JSON.stringify(canonicalizeOpsForKey(ops, idxSlotMap, setExprTypes))}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const variantName = this.allocateVariantName(
      preferredActionVariantName(ops, this.variants.length),
    );
    const bodyLines: string[] = [];
    const effectExprs: string[] = [];
    let valCursor = 0;
    for (const op of ops) {
      const valParam = op.op === "set_expr" ? `__val_${valCursor++}` : undefined;
      const emitted = this.emitSingleOp(op, idxSlotMap, valParam);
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
    scopedByIndex?: boolean,
  ): string {
    const fieldIdent = assertIdent(field, "state field");
    const decl = this.getDecl(fieldIdent);
    const isScoped = Boolean(scopedByIndex || isScopedDecl(decl));
    const hasTemplate = formatTemplate !== undefined;
    const scopeTag = isScoped ? ":scoped" : "";
    const key = hasTemplate
      ? `setter:${fieldIdent}${scopeTag}:fmt:${formatTemplate}`
      : `setter:${fieldIdent}${scopeTag}:raw`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    let payloadType: string;
    let bodyLines: string[];

    const assign = (rhs: string) =>
      isScoped ? `self.${fieldIdent}.insert(__idx, ${rhs});` : `self.${fieldIdent} = ${rhs};`;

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
      ...(isScoped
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
  const fields: string[] = [];
  const defaults: string[] = [];

  for (const decl of collector.decls) {
    const field = assertIdent(decl.id, "state field");
    if (isScopedDecl(decl)) {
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
        default:
          throw new StaticEvalError(`Scoped state is not supported for kind "${decl.kind}".`);
      }
      fields.push(`    pub ${field}: std::collections::HashMap<usize, ${mapValType}>,`);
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
