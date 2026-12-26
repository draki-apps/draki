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

export interface EmittedMsgVariant {
  variantName: string;
  payloadType?: string;
  bodyLines: string[];
  effectExprs: string[];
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
      case "set_string": return sanitizeVariantSeed(`Set_${only.field}`);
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

  private emitEffectArgExpr(arg: EffectArgExpr): string {
    switch (arg.kind) {
      case "string":
      case "param":
      case "route_pathname":
        return `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg)})`;
      case "number":
        return Number.isFinite(arg.value) ? emitJsonNumberLiteralExpr(arg.value) : `"null"`;
      case "boolean":
        return String(arg.value);
      case "state": {
        const field = assertIdent(arg.field, "state field");
        const decl = this.getDecl(field);
        if (decl.kind === "bool" || decl.kind === "int") {
          return `self.${field}`;
        }
        if (decl.kind === "float" || decl.kind === "pane_grid") {
          return `if self.${field}.is_finite() { self.${field}.to_string() } else { "null".to_string() }`;
        }
        return `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg)})`;
      }
    }
  }

  private emitEffectArgAsString(arg: EffectArgExpr): string {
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

  private emitEffectArgAsStrRef(arg: EffectArgExpr): string {
    const raw = this.emitEffectArgAsString(arg);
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
  ): { expr: string; nativeTypeMatchesHint: boolean } {
    if (hint === "str") {
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg)})`,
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
          return { expr: `self.${field}`, nativeTypeMatchesHint: true };
        }
      }
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg)})`,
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
          return { expr: `self.${field}`, nativeTypeMatchesHint: true };
        }
        if (decl.kind === "float") {
          return {
            expr: `if self.${field}.is_finite() { self.${field}.to_string() } else { super::__draki_json_string(&self.${field}.to_string()) }`,
            nativeTypeMatchesHint: true,
          };
        }
      }
      return {
        expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg)})`,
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
      if (decl.kind === "bool" || decl.kind === "int") {
        return { expr: `self.${field}`, nativeTypeMatchesHint: true };
      }
      if (decl.kind === "float") {
        return {
          expr: `if self.${field}.is_finite() { self.${field}.to_string() } else { super::__draki_json_string(&self.${field}.to_string()) }`,
          nativeTypeMatchesHint: true,
        };
      }
    }
    return {
      expr: `super::__draki_json_string(${this.emitEffectArgAsStrRef(arg)})`,
      nativeTypeMatchesHint: true,
    };
  }

  private emitI18nPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
  ): string | null {
    if (op.command === "set_locale" && op.args.length >= 1) {
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}))`;
    }
    if (op.command === "clear_overrides") {
      if (op.args.length === 0) return '"{}".to_string()';
      return `format!("{{\\"locale\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}))`;
    }
    if (op.command === "load_json" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"json\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}))`;
    }
    if (op.command === "load_file" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"path\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}))`;
    }
    if (op.command === "set_override" && op.args.length >= 3) {
      return `format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!)}))`;
    }
    if (op.command === "remove_override" && op.args.length >= 2) {
      return `format!("{{\\"locale\\":{},\\"key\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}))`;
    }
    if (op.command === "resolve" && op.args.length >= 1 && (op.args.length - 1) % 2 === 0) {
      const keyExpr = `super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)})`;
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
          const val = this.emitI18nJsonValueExpr(valArg, parsedKey.hint);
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
          const val = this.emitI18nJsonValueExpr(valArg, undefined);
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
        fmtArgs.push(`super::__draki_json_string(${this.emitEffectArgAsStrRef(pair.keyArg)})`);
        fmtArgs.push(pair.val.expr);
      }
      const fmt = `{{"key":{},"args":[${entries.join(",")}]}}`;
      return `format!(${escapeRustString(fmt)}, ${fmtArgs.join(", ")})`;
    }
    return null;
  }

  private emitMultiWindowPayloadExpr(
    op: Extract<LocalStateOp, { op: "plugin_effect" }>,
  ): string | null {
    if (op.command === "open" && op.args.length >= 9) {
      return `format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!)}), ${this.emitEffectArgExpr(op.args[3]!)}, ${this.emitEffectArgExpr(op.args[4]!)}, ${this.emitEffectArgExpr(op.args[5]!)}, ${this.emitEffectArgExpr(op.args[6]!)}, ${this.emitEffectArgExpr(op.args[7]!)}, ${this.emitEffectArgExpr(op.args[8]!)})`;
    }
    if ((op.command === "close" || op.command === "focus") && op.args.length >= 1) {
      return `format!("{{\\"label\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}))`;
    }
    if (op.command === "navigate" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"route\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}))`;
    }
    if (op.command === "set_title" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}))`;
    }
    if (op.command === "set_size" && op.args.length >= 3) {
      return `format!("{{\\"label\\":{},\\"width\\":{},\\"height\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), ${this.emitEffectArgExpr(op.args[1]!)}, ${this.emitEffectArgExpr(op.args[2]!)})`;
    }
    if (op.command === "set_position" && op.args.length >= 3) {
      return `format!("{{\\"label\\":{},\\"x\\":{},\\"y\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), ${this.emitEffectArgExpr(op.args[1]!)}, ${this.emitEffectArgExpr(op.args[2]!)})`;
    }
    if (op.command === "set_visible" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), ${this.emitEffectArgExpr(op.args[1]!)})`;
    }
    if (op.command === "set_always_on_top" && op.args.length >= 2) {
      return `format!("{{\\"label\\":{},\\"value\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), ${this.emitEffectArgExpr(op.args[1]!)})`;
    }
    if (op.command === "broadcast" && op.args.length >= 3) {
      return `format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!)}))`;
    }
    if (op.command === "send_message" && op.args.length >= 4) {
      return `format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[3]!)}))`;
    }
    return null;
  }

  private emitPluginPayloadExpr(op: Extract<LocalStateOp, { op: "plugin_effect" }>): string {
    if (op.plugin === "i18n") {
      const i18nExpr = this.emitI18nPayloadExpr(op);
      if (i18nExpr !== null) return i18nExpr;
    }
    if (op.plugin === "multi-window") {
      const mwExpr = this.emitMultiWindowPayloadExpr(op);
      if (mwExpr !== null) return mwExpr;
    }
    if (op.plugin === "notification" && op.command === "send") {
      if (op.args.length === 0) return '"{}".to_string()';
      if (op.args.length === 1) {
        return `format!("{{\\"title\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}))`;
      }
      return `format!("{{\\"title\\":{},\\"body\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}))`;
    }
    if (op.plugin === "dialog" && op.args.length === 0) {
      return '"{}".to_string()';
    }
    if (op.args.length === 0) return "String::new()";
    if (op.args.length === 1) return this.emitEffectArgAsString(op.args[0]!);
    return `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((a) => this.emitEffectArgAsString(a)).join(", ")})`;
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

  private emitSingleOp(op: LocalStateOp): { bodyLines: string[]; effectExpr?: string } {
    switch (op.op) {
      case "set_bool": {
        const field = assertIdent(op.field, "state field");
        return { bodyLines: [`self.${field} = ${op.value};`] };
      }
      case "toggle": {
        const field = assertIdent(op.field, "state field");
        return { bodyLines: [`self.${field} = !self.${field};`] };
      }
      case "set_number": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}`;
        return { bodyLines: [`self.${field} = ${lit};`] };
      }
      case "inc": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        return { bodyLines: [`self.${field} += ${lit};`] };
      }
      case "dec": {
        const field = assertIdent(op.field, "state field");
        const decl = this.getDecl(field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        return { bodyLines: [`self.${field} -= ${lit};`] };
      }
      case "set_string": {
        const field = assertIdent(op.field, "state field");
        return { bodyLines: [`self.${field} = ${escapeRustString(op.value)}.to_string();`] };
      }
      case "clear_string": {
        const field = assertIdent(op.field, "state field");
        return { bodyLines: [`self.${field}.clear();`] };
      }
      case "cycle_string": {
        const field = assertIdent(op.field, "state field");
        if (op.options.length === 0) {
          throw new StaticEvalError(`cycle_string on "${field}" requires at least one option.`);
        }
        const list = op.options.map(escapeRustString).join(", ");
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
        return {
          bodyLines: [`self.${field}.push(${escapeRustString(op.value)}.to_string());`],
        };
      }
      case "push_from": {
        const field = assertIdent(op.field, "state field");
        const sourceField = assertIdent(op.source_field, "state field");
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
      case "clear_list": {
        const field = assertIdent(op.field, "state field");
        return { bodyLines: [`self.${field}.clear();`] };
      }
      case "remove_at": {
        const field = assertIdent(op.field, "state field");
        if (op.index_literal !== undefined) {
          const idx = Math.max(0, Math.trunc(op.index_literal));
          return {
            bodyLines: [
              `if ${idx} < self.${field}.len() {`,
              `    self.${field}.remove(${idx});`,
              "}",
            ],
          };
        }
        throw new StaticEvalError(
          `Indexed removeAt(idx) on "${field}" cannot be batched inside a unit action.`,
        );
      }
      case "clipboard_write": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `draki_web_core::WebEffect::ClipboardWrite(${this.emitEffectArgAsString(op.value)})`,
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
      case "widget_focus":
      case "widget_focus_next":
      case "widget_focus_previous":
      case "widget_snap_to_end":
        return { bodyLines: [] };
      case "plugin_effect": {
        this.hasAsyncOps = true;
        const payloadExpr = this.emitPluginPayloadExpr(op);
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

  public registerAction(ops: readonly LocalStateOp[]): string {
    const key = `action:${JSON.stringify(ops)}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const variantName = this.allocateVariantName(
      preferredActionVariantName(ops, this.variants.length),
    );
    const bodyLines: string[] = [];
    const effectExprs: string[] = [];
    for (const op of ops) {
      const emitted = this.emitSingleOp(op);
      bodyLines.push(...emitted.bodyLines);
      if (emitted.effectExpr) effectExprs.push(emitted.effectExpr);
    }
    this.variants.push({ variantName, bodyLines, effectExprs });
    this.dedupKeyToVariant.set(key, variantName);
    return variantName;
  }

  public registerSetter(field: string, formatTemplate?: string): string {
    const fieldIdent = assertIdent(field, "state field");
    const hasTemplate = formatTemplate !== undefined;
    const key = hasTemplate
      ? `setter:${fieldIdent}:fmt:${formatTemplate}`
      : `setter:${fieldIdent}:raw`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const decl = this.getDecl(fieldIdent);
    let payloadType: string;
    let bodyLines: string[];

    if (decl.kind === "bool") {
      payloadType = "bool";
      bodyLines = [`self.${fieldIdent} = v;`];
    } else if (decl.kind === "float") {
      payloadType = "f32";
      bodyLines = [`self.${fieldIdent} = v;`];
    } else if (decl.kind === "int") {
      payloadType = "i32";
      bodyLines = [`self.${fieldIdent} = v;`];
    } else if (decl.kind === "string") {
      payloadType = "String";
      if (hasTemplate) {
        bodyLines = formatTemplate.includes("{}")
          ? [
              `self.${fieldIdent} = format!(${escapeRustString(formatSetterTemplate(formatTemplate))});`,
            ]
          : ["let _ = v;", `self.${fieldIdent} = ${escapeRustString(formatTemplate)}.to_string();`];
      } else {
        bodyLines = [`self.${fieldIdent} = v;`];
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
    this.variants.push({ variantName, payloadType, bodyLines, effectExprs: [] });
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
        v.payloadType ? `        ${v.variantName}(${v.payloadType}),` : `        ${v.variantName},`,
      ),
      "    }",
    );

    const arms: string[] = [];
    for (const v of collector.variants) {
      const pat = v.payloadType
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
