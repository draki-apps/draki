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

export interface RegisteredActionInfo {
  variantName: string;
  indexVars: string[];
  setExprOps: Array<Extract<LocalStateOp, { op: "set_expr" }>>;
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

  private emitScopedStateRead(
    decl: LocalStateDecl,
    field: string,
    idxParam: string,
    asOwnedString: boolean,
  ): string {
    switch (decl.kind) {
      case "string":
        return `self.${field}.get(&${idxParam}).map(|s| s.as_str()).unwrap_or(${escapeRustString(decl.initial)}).to_string()`;
      case "string_list":
        if (asOwnedString) {
          return `self.${field}.get(&${idxParam}).map(|v| v.join(",")).unwrap_or_else(|| ${escapeRustString(decl.initial.join(","))}.to_string())`;
        }
        return decl.initial.length === 0
          ? `self.${field}.get(&${idxParam}).cloned().unwrap_or_default()`
          : `self.${field}.get(&${idxParam}).cloned().unwrap_or_else(|| vec![${decl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ")}])`;
      case "bool":
        return `self.${field}.get(&${idxParam}).copied().unwrap_or(${decl.initial}).to_string()`;
      case "int":
        return `self.${field}.get(&${idxParam}).copied().unwrap_or(${Math.round(decl.initial)}).to_string()`;
      case "float":
        return `self.${field}.get(&${idxParam}).copied().unwrap_or(${formatFloat(decl.initial)}).to_string()`;
      default:
        return `self.${field}.to_string()`;
    }
  }

  private emitEffectArgExpr(
    arg: EffectArgExpr,
    idxParamOf?: (idxVar: string) => string,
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
        if ("scoped_by_index" in decl && decl.scoped_by_index && arg.index_var && idxParamOf) {
          return this.emitScopedStateRead(decl, field, idxParamOf(arg.index_var), false);
        }
        if (decl.kind === "string" || decl.kind === "string_list") {
          return `self.${field}.clone()`;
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

  private emitEffectArgAsString(
    arg: EffectArgExpr,
    idxParamOf?: (idxVar: string) => string,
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
        if ("scoped_by_index" in decl && decl.scoped_by_index && arg.index_var && idxParamOf) {
          return this.emitScopedStateRead(decl, field, idxParamOf(arg.index_var), true);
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
    idxParamOf?: (idxVar: string) => string,
  ): string {
    const raw = this.emitEffectArgAsString(arg, idxParamOf);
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
    idxParamOf?: (idxVar: string) => string,
  ): { expr: string; nativeTypeMatchesHint: boolean } {
    const readNumericOrBoolState = (
      field: string,
      decl: LocalStateDecl,
    ): { boolExpr?: string; intExpr?: string; floatExpr?: string } => {
      if ("scoped_by_index" in decl && decl.scoped_by_index && arg.kind === "state" && arg.index_var && idxParamOf) {
        const idx = idxParamOf(arg.index_var);
        if (decl.kind === "bool") {
          return { boolExpr: `self.${field}.get(&${idx}).copied().unwrap_or(${decl.initial})` };
        }
        if (decl.kind === "int") {
          return { intExpr: `self.${field}.get(&${idx}).copied().unwrap_or(${Math.round(decl.initial)})` };
        }
        if (decl.kind === "float") {
          const val = `self.${field}.get(&${idx}).copied().unwrap_or(${formatFloat(decl.initial)})`;
          return {
            floatExpr: `{ let __v = ${val}; if __v.is_finite() { __v.to_string() } else { super::__draki_json_string(&__v.to_string()) } }`,
          };
        }
        return {};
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
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxParamOf)})`,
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
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxParamOf)})`,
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
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxParamOf)})`,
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
      expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg, idxParamOf)})`,
      nativeTypeMatchesHint: true,
    };
  }

  private emitI18nPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    idxParamOf?: (idxVar: string) => string,
  ): string | null {
    if (op.command === "set_locale" && op.args.length >= 1) {
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}))`;
    }
    if (op.command === "clear_overrides") {
      if (op.args.length === 0) return '"{}".to_string()';
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}))`;
    }
    if (op.command === "load_json" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"json\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}))`;
    }
    if (op.command === "load_file" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"path\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}))`;
    }
    if (op.command === "set_override" && op.args.length >= 3) {
      return `format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, idxParamOf)}))`;
    }
    if (op.command === "remove_override" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"key\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}))`;
    }
    if (op.command === "resolve" && op.args.length >= 1 && (op.args.length - 1) % 2 === 0) {
      const keyExpr = `super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)})`;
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
          const val = this.emitI18nJsonValueExpr(valArg, parsedKey.hint, idxParamOf);
          if (!val.nativeTypeMatchesHint || seenKeys.has(parsedKey.name)) {
            useObject = false;
          }
          seenKeys.add(parsedKey.name);
          pairs.push({ keyArg, valArg, parsedKey, val });
        } else {
          useObject = false;
          const val = this.emitI18nJsonValueExpr(valArg, undefined, idxParamOf);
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
        fmtArgs.push(`super::__draki_json_string(${this.emitEffectArgAsStrRef(pair.keyArg, idxParamOf)})`);
        fmtArgs.push(pair.val.expr);
      }
      const fmt = `{{"key":{},"args":[${entries.join(",")}]}}`;
      return `format!(${escapeRustString(fmt)}, ${fmtArgs.join(", ")})`;
    }
    return null;
  }

  private emitPluginPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
    idxParamOf?: (idxVar: string) => string,
  ): string {
    if (op.plugin === "i18n") {
      const i18nExpr = this.emitI18nPayloadExpr(op, idxParamOf);
      if (i18nExpr !== null) return i18nExpr;
    }
    if (op.plugin === "notification" && op.command === "send") {
      if (op.args.length === 0) return '"{}".to_string()';
      if (op.args.length === 1) {
        return `format!("{{\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}))`;
      }
      return `format!("{{\\"title\\":{},\\"body\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}))`;
    }
    if (op.plugin === "dialog" && op.args.length === 0) {
      return '"{}".to_string()';
    }
    if (op.plugin === "multi-window") {
      if (op.command === "open" && op.args.length >= 9) {
        return `format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, idxParamOf)}), ${this.emitEffectArgExpr(op.args[3]!, idxParamOf)}, ${this.emitEffectArgExpr(op.args[4]!, idxParamOf)}, ${this.emitEffectArgExpr(op.args[5]!, idxParamOf)}, ${this.emitEffectArgExpr(op.args[6]!, idxParamOf)}, ${this.emitEffectArgExpr(op.args[7]!, idxParamOf)}, ${this.emitEffectArgExpr(op.args[8]!, idxParamOf)})`;
      }
      if (op.command === "navigate" && op.args.length >= 2) {
        return `format!("{{\\"label\\":{},\\"route\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}))`;
      }
      if (op.command === "set_title" && op.args.length >= 2) {
        return `format!("{{\\"label\\":{},\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}))`;
      }
      if (op.command === "set_size" && op.args.length >= 3) {
        return `format!("{{\\"label\\":{},\\"width\\":{},\\"height\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), ${this.emitEffectArgExpr(op.args[1]!, idxParamOf)}, ${this.emitEffectArgExpr(op.args[2]!, idxParamOf)})`;
      }
      if (op.command === "broadcast" && op.args.length >= 3) {
        return `format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, idxParamOf)}))`;
      }
      if (op.command === "send_message" && op.args.length >= 4) {
        return `format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!, idxParamOf)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[3]!, idxParamOf)}))`;
      }
    }
    if (op.args.length === 0) return "String::new()";
    if (op.args.length === 1) return this.emitEffectArgAsString(op.args[0]!, idxParamOf);
    return `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((a) => this.emitEffectArgAsString(a, idxParamOf)).join(", ")})`;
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

  private emitSingleOp(
    op: LocalStateOp,
    idxParamOf: (idxVar: string) => string,
    nextSetExprParam: () => string,
  ): { bodyLines: string[]; effectExpr?: string } {
    switch (op.op) {
      case "set_bool": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        if (decl && "scoped_by_index" in decl && decl.scoped_by_index && op.index_var) {
          return { bodyLines: [`self.${field}.insert(${idxParamOf(op.index_var)}, ${op.value});`] };
        }
        return { bodyLines: [`self.${field} = ${op.value};`] };
      }
      case "toggle": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        if (decl?.kind === "bool" && decl.scoped_by_index && op.index_var) {
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${idxParamOf(op.index_var)}).or_insert(${decl.initial});`,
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
        if ("scoped_by_index" in decl && decl.scoped_by_index && op.index_var) {
          return { bodyLines: [`self.${field}.insert(${idxParamOf(op.index_var)}, ${lit});`] };
        }
        return { bodyLines: [`self.${field} = ${lit};`] };
      }
      case "inc": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        if (
          (decl.kind === "int" || decl.kind === "float") &&
          decl.scoped_by_index &&
          op.index_var
        ) {
          const initLit =
            decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}`;
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${idxParamOf(op.index_var)}).or_insert(${initLit});`,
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
        if (
          (decl.kind === "int" || decl.kind === "float") &&
          decl.scoped_by_index &&
          op.index_var
        ) {
          const initLit =
            decl.kind === "float" ? formatFloat(decl.initial) : `${Math.round(decl.initial)}`;
          return {
            bodyLines: [
              `let __entry = self.${field}.entry(${idxParamOf(op.index_var)}).or_insert(${initLit});`,
              `*__entry -= ${lit};`,
            ],
          };
        }
        return { bodyLines: [`self.${field} -= ${lit};`] };
      }
      case "set_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        if (decl && "scoped_by_index" in decl && decl.scoped_by_index && op.index_var) {
          return {
            bodyLines: [
              `self.${field}.insert(${idxParamOf(op.index_var)}, ${escapeRustString(op.value)}.to_string());`,
            ],
          };
        }
        return { bodyLines: [`self.${field} = ${escapeRustString(op.value)}.to_string();`] };
      }
      case "clear_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        if (decl && "scoped_by_index" in decl && decl.scoped_by_index && op.index_var) {
          return {
            bodyLines: [`self.${field}.insert(${idxParamOf(op.index_var)}, String::new());`],
          };
        }
        return { bodyLines: [`self.${field}.clear();`] };
      }
      case "cycle_string": {
        const field = assertIdent(op.field, "state field");
        const decl = this.declMap.get(field);
        const list = op.options.map(escapeRustString).join(", ");
        if (decl?.kind === "string" && decl.scoped_by_index && op.index_var) {
          const idx = idxParamOf(op.index_var);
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
        if (decl?.kind === "string_list" && decl.scoped_by_index && op.index_var) {
          const initVec = this.initialListExpr(decl);
          return {
            bodyLines: [
              `self.${field}.entry(${idxParamOf(op.index_var)}).or_insert_with(|| ${initVec}).push(${escapeRustString(op.value)}.to_string());`,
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
        const targetScoped =
          targetDecl?.kind === "string_list" && Boolean(targetDecl.scoped_by_index && op.index_var);
        const sourceScoped =
          sourceDecl?.kind === "string" &&
          Boolean(sourceDecl.scoped_by_index && op.source_index_var);

        if (!targetScoped && !sourceScoped) {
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
          sourceScoped && sourceDecl?.kind === "string"
            ? `self.${sourceField}.get(&${idxParamOf(op.source_index_var!)}).map(|s| s.as_str()).unwrap_or(${escapeRustString(sourceDecl.initial)}).to_string()`
            : `self.${sourceField}.clone()`;
        lines.push(`let __src = ${srcExpr};`);
        const pushExpr = (valExpr: string) =>
          targetScoped && targetDecl?.kind === "string_list"
            ? `self.${field}.entry(${idxParamOf(op.index_var!)}).or_insert_with(|| ${this.initialListExpr(targetDecl)}).push(${valExpr});`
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
        if (decl && "scoped_by_index" in decl && decl.scoped_by_index && op.index_var) {
          return {
            bodyLines: [`self.${field}.insert(${idxParamOf(op.index_var)}, Vec::new());`],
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
              ? idxParamOf(op.index_var)
              : undefined;
        if (removeIdx === undefined) {
          throw new StaticEvalError(
            `Indexed removeAt(idx) on "${field}" requires a literal index or loop index variable.`,
          );
        }
        if (decl?.kind === "string_list" && decl.scoped_by_index && op.scope_index_var) {
          const initVec = this.initialListExpr(decl);
          return {
            bodyLines: [
              `let __list = self.${field}.entry(${idxParamOf(op.scope_index_var)}).or_insert_with(|| ${initVec});`,
              `if ${removeIdx} < __list.len() {`,
              `    __list.remove(${removeIdx});`,
              "}",
            ],
          };
        }
        return {
          bodyLines: [
            `if ${removeIdx} < self.${field}.len() {`,
            `    self.${field}.remove(${removeIdx});`,
            "}",
          ],
        };
      }
      case "set_expr": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const valParam = nextSetExprParam();
        if ("scoped_by_index" in decl && decl.scoped_by_index && op.index_var) {
          return {
            bodyLines: [`self.${field}.insert(${idxParamOf(op.index_var)}, ${valParam});`],
          };
        }
        return { bodyLines: [`self.${field} = ${valParam};`] };
      }
      case "clipboard_write": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::ClipboardWrite(${this.emitEffectArgExpr(op.value, idxParamOf)})`,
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
        const payloadExpr = this.emitPluginPayloadExpr(op, idxParamOf);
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
    const setExprOps: Array<Extract<LocalStateOp, { op: "set_expr" }>> = [];

    for (const op of ops) {
      if ("index_var" in op && op.index_var !== undefined) addIndexVar(op.index_var);
      if (op.op === "push_from" && op.source_index_var !== undefined) {
        addIndexVar(op.source_index_var);
      }
      if (op.op === "remove_at" && op.scope_index_var !== undefined) {
        addIndexVar(op.scope_index_var);
      }
      if (op.op === "clipboard_write" && op.value.kind === "state" && op.value.index_var) {
        addIndexVar(op.value.index_var);
      }
      if (op.op === "plugin_effect") {
        for (const a of op.args) {
          if (a.kind === "state" && a.index_var) addIndexVar(a.index_var);
        }
      }
      if (op.op === "set_expr") {
        setExprOps.push(op);
      }
    }

    const normIdx = (v: string | undefined) =>
      v === undefined ? undefined : `#idx${indexSlotMap.get(v)}`;
    const normEffectArg = (a: EffectArgExpr) =>
      a.kind === "state" && a.index_var ? { ...a, index_var: normIdx(a.index_var) } : a;
    const normalizedOps = ops.map((op) => {
      if (op.op === "set_expr") {
        return {
          op: op.op,
          field: op.field,
          value_kind: op.value_kind,
          ...(op.index_var ? { index_var: normIdx(op.index_var) } : {}),
        };
      }
      if (op.op === "push_from") {
        return {
          ...op,
          ...(op.index_var ? { index_var: normIdx(op.index_var) } : {}),
          ...(op.source_index_var ? { source_index_var: normIdx(op.source_index_var) } : {}),
        };
      }
      if (op.op === "remove_at") {
        return {
          ...op,
          ...(op.index_var ? { index_var: normIdx(op.index_var) } : {}),
          ...(op.scope_index_var ? { scope_index_var: normIdx(op.scope_index_var) } : {}),
        };
      }
      if (op.op === "clipboard_write") {
        return { ...op, value: normEffectArg(op.value) };
      }
      if (op.op === "plugin_effect") {
        return { ...op, args: op.args.map(normEffectArg) };
      }
      if ("index_var" in op && op.index_var) {
        return { ...op, index_var: normIdx(op.index_var) };
      }
      return op;
    });

    const key = `action:${JSON.stringify(normalizedOps)}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) {
      return { variantName: existing, indexVars, setExprOps };
    }

    const payloadTypes: string[] = indexVars.map(() => "usize");
    for (const se of setExprOps) {
      const decl = this.getDecl(assertIdent(se.field, "state field"));
      if (decl.kind === "bool") payloadTypes.push("bool");
      else if (decl.kind === "int") payloadTypes.push("i32");
      else if (decl.kind === "float") payloadTypes.push("f32");
      else if (decl.kind === "string") payloadTypes.push("String");
      else {
        throw new StaticEvalError(
          `Dynamic setter on "${se.field}" (${decl.kind}) is not supported.`,
        );
      }
    }

    const totalParams = payloadTypes.length;
    const paramNameForSlot = (slot: number) => (totalParams === 1 ? "v" : `v${slot}`);
    const idxParamOf = (idxVar: string): string => {
      const slot = indexSlotMap.get(idxVar);
      if (slot === undefined) {
        throw new StaticEvalError(`Missing loop index slot for "${idxVar}".`);
      }
      return paramNameForSlot(slot);
    };
    let setExprCursor = 0;
    const nextSetExprParam = (): string => paramNameForSlot(indexVars.length + setExprCursor++);

    const variantName = this.allocateVariantName(
      preferredActionVariantName(ops, this.variants.length),
    );
    const bodyLines: string[] = [];
    const effectExprs: string[] = [];
    for (const op of ops) {
      const emitted = this.emitSingleOp(op, idxParamOf, nextSetExprParam);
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
    return { variantName, indexVars, setExprOps };
  }

  public registerAction(ops: readonly LocalStateOp[]): string {
    return this.registerActionWithParams(ops).variantName;
  }

  public registerSetter(field: string, formatTemplate?: string, scoped = false): string {
    const fieldIdent = assertIdent(field, "state field");
    const hasTemplate = formatTemplate !== undefined;
    const decl = this.getDecl(fieldIdent);
    const isScoped = Boolean(scoped && "scoped_by_index" in decl && decl.scoped_by_index);
    const scopeTag = isScoped ? ":scoped" : "";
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
      ...(isScoped ? { payloadTypes: ["usize", valueType] } : { payloadType: valueType }),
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
  const fields: string[] = [];
  const defaults: string[] = [];

  for (const decl of collector.decls) {
    const field = assertIdent(decl.id, "state field");
    const isScoped = "scoped_by_index" in decl && Boolean(decl.scoped_by_index);
    switch (decl.kind) {
      case "bool":
        if (isScoped) {
          fields.push(`    pub ${field}: std::collections::HashMap<usize, bool>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: bool,`);
          defaults.push(`            ${field}: ${decl.initial},`);
        }
        break;
      case "int":
        if (isScoped) {
          fields.push(`    pub ${field}: std::collections::HashMap<usize, i32>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: i32,`);
          defaults.push(`            ${field}: ${Math.round(decl.initial)},`);
        }
        break;
      case "float":
        if (isScoped) {
          fields.push(`    pub ${field}: std::collections::HashMap<usize, f32>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: f32,`);
          defaults.push(`            ${field}: ${formatFloat(decl.initial)},`);
        }
        break;
      case "string":
        if (isScoped) {
          fields.push(`    pub ${field}: std::collections::HashMap<usize, String>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: String,`);
          defaults.push(`            ${field}: ${escapeRustString(decl.initial)}.to_string(),`);
        }
        break;
      case "string_list": {
        if (isScoped) {
          fields.push(`    pub ${field}: std::collections::HashMap<usize, Vec<String>>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: Vec<String>,`);
          const items = decl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
          defaults.push(`            ${field}: vec![${items}],`);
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
