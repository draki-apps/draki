import type { EffectArgExpr, LocalStateOp } from "../types.ts";
import { escapeFormatLiteral, escapeRustString } from "./primitives.ts";

export type I18nArgHint = "str" | "int" | "num" | "float" | "bool";

const I18N_HINTS = new Set<I18nArgHint>(["str", "int", "num", "float", "bool"]);

export function parseI18nTypedKey(rawKey: string): { name: string; hint?: I18nArgHint } {
  const colonIdx = rawKey.lastIndexOf(":");
  if (colonIdx > 0) {
    const suffix = rawKey.slice(colonIdx + 1);
    if (I18N_HINTS.has(suffix as I18nArgHint)) {
      return { name: rawKey.slice(0, colonIdx), hint: suffix as I18nArgHint };
    }
  }
  return { name: rawKey };
}

/** True when stripping one typed suffix still leaves another (`count:int:str`). */
export function hasAmbiguousStrippedSuffix(rawKey: string): boolean {
  const parsed = parseI18nTypedKey(rawKey);
  return parsed.hint !== undefined && parseI18nTypedKey(parsed.name).hint !== undefined;
}

export function emitJsonNumberLiteralExpr(value: number): string {
  if (!Number.isFinite(value)) {
    return `super::__draki_json_string(${escapeRustString(String(value))})`;
  }
  if (Number.isSafeInteger(value)) {
    if (value >= -2_147_483_648 && value <= 2_147_483_647) {
      return Object.is(value, -0) ? "0" : String(value);
    }
    return `${value}_i64`;
  }
  const text = String(value);
  return `${text.includes(".") || text.includes("e") || text.includes("E") ? text : `${text}.0`}_f64`;
}

type PluginEffectOp = Extract<LocalStateOp, { op: "plugin_effect" }>;

export interface I18nJsonValueFns {
  strRef(arg: EffectArgExpr): string;
  readBoolState(arg: Extract<EffectArgExpr, { kind: "state" }>): string | undefined;
  readIntState(arg: Extract<EffectArgExpr, { kind: "state" }>): string | undefined;
  readFloatState(arg: Extract<EffectArgExpr, { kind: "state" }>): string | undefined;
}

export function emitI18nJsonValueExpr(
  arg: EffectArgExpr,
  hint: I18nArgHint | undefined,
  fns: I18nJsonValueFns,
): { expr: string; nativeTypeMatchesHint: boolean } {
  const stringFallback = (matches: boolean) => ({
    expr: `super::__draki_json_string(${fns.strRef(arg)})`,
    nativeTypeMatchesHint: matches,
  });
  if (hint === "str") return stringFallback(true);
  if (hint === "bool") {
    if (arg.kind === "boolean") return { expr: String(arg.value), nativeTypeMatchesHint: true };
    if (arg.kind === "state") {
      const expr = fns.readBoolState(arg);
      if (expr) return { expr, nativeTypeMatchesHint: true };
    }
    return stringFallback(false);
  }
  if (hint === "num" || hint === "int" || hint === "float") {
    if (arg.kind === "number") {
      return { expr: emitJsonNumberLiteralExpr(arg.value), nativeTypeMatchesHint: true };
    }
    if (arg.kind === "state") {
      const intExpr = fns.readIntState(arg);
      if (intExpr) return { expr: intExpr, nativeTypeMatchesHint: true };
      const floatExpr = fns.readFloatState(arg);
      if (floatExpr) return { expr: floatExpr, nativeTypeMatchesHint: true };
    }
    return stringFallback(false);
  }
  if (arg.kind === "boolean") return { expr: String(arg.value), nativeTypeMatchesHint: true };
  if (arg.kind === "number") {
    return { expr: emitJsonNumberLiteralExpr(arg.value), nativeTypeMatchesHint: true };
  }
  if (arg.kind === "state") {
    const boolExpr = fns.readBoolState(arg);
    if (boolExpr) return { expr: boolExpr, nativeTypeMatchesHint: true };
    const intExpr = fns.readIntState(arg);
    if (intExpr) return { expr: intExpr, nativeTypeMatchesHint: true };
    const floatExpr = fns.readFloatState(arg);
    if (floatExpr) return { expr: floatExpr, nativeTypeMatchesHint: true };
  }
  return stringFallback(true);
}

export interface PluginPayloadFns {
  strRef(arg: EffectArgExpr): string;
  valueExpr(arg: EffectArgExpr): string;
  asString(arg: EffectArgExpr): string;
  formatArg(arg: EffectArgExpr): string;
  jsonValue(
    arg: EffectArgExpr,
    hint: I18nArgHint | undefined,
  ): { expr: string; nativeTypeMatchesHint: boolean };
}

function jsonString(fns: PluginPayloadFns, arg: EffectArgExpr): string {
  return `super::__draki_json_string(${fns.strRef(arg)})`;
}

export function emitI18nPayloadExpr(op: PluginEffectOp, fns: PluginPayloadFns): string | null {
  if (op.command === "set_locale" && op.args.length >= 1) {
    return `format!("{{\\"locale\\":{}}}", ${jsonString(fns, op.args[0]!)})`;
  }
  if (op.command === "clear_overrides") {
    if (op.args.length === 0) return '"{}".to_string()';
    return `format!("{{\\"locale\\":{}}}", ${jsonString(fns, op.args[0]!)})`;
  }
  if (op.command === "load_json" && op.args.length >= 2) {
    return `format!("{{\\"locale\\":{},\\"json\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (op.command === "load_yaml" && op.args.length >= 2) {
    return `format!("{{\\"locale\\":{},\\"yaml\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (op.command === "load_toml" && op.args.length >= 2) {
    return `format!("{{\\"locale\\":{},\\"toml\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (op.command === "load_file" && op.args.length >= 2) {
    return `format!("{{\\"locale\\":{},\\"path\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (op.command === "load_dir" && op.args.length >= 1) {
    return `format!("{{\\"path\\":{}}}", ${jsonString(fns, op.args[0]!)})`;
  }
  if (op.command === "set_override" && op.args.length >= 3) {
    return `format!("{{\\"locale\\":{},\\"key\\":{},\\"template\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)}, ${jsonString(fns, op.args[2]!)})`;
  }
  if (op.command === "remove_override" && op.args.length >= 2) {
    return `format!("{{\\"locale\\":{},\\"key\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (op.command === "resolve" && op.args.length >= 1 && (op.args.length - 1) % 2 === 0) {
    const keyExpr = jsonString(fns, op.args[0]!);
    if (op.args.length === 1) return `format!("{{\\"key\\":{}}}", ${keyExpr})`;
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
        const ambiguous = hasAmbiguousStrippedSuffix(keyArg.value);
        const val = fns.jsonValue(valArg, parsedKey.hint);
        if (ambiguous || !val.nativeTypeMatchesHint || seenKeys.has(parsedKey.name)) {
          useObject = false;
        }
        seenKeys.add(parsedKey.name);
        pairs.push({ keyArg, valArg, parsedKey, val });
      } else {
        useObject = false;
        pairs.push({ keyArg, valArg, val: fns.jsonValue(valArg, undefined) });
      }
    }

    const fmtArgs: string[] = [keyExpr];
    if (useObject) {
      const entries: string[] = [];
      for (const pair of pairs) {
        entries.push(`${escapeFormatLiteral(JSON.stringify(pair.parsedKey!.name))}:{}`);
        fmtArgs.push(pair.val.expr);
      }
      const fmt = `{{"key":{},"args":{{${entries.join(",")}}}}}`;
      return `format!(${escapeRustString(fmt)}, ${fmtArgs.join(", ")})`;
    }

    const entries: string[] = [];
    for (const pair of pairs) {
      entries.push("[{},{}]");
      fmtArgs.push(jsonString(fns, pair.keyArg));
      fmtArgs.push(pair.val.expr);
    }
    const fmt = `{{"key":{},"args":[${entries.join(",")}]}}`;
    return `format!(${escapeRustString(fmt)}, ${fmtArgs.join(", ")})`;
  }
  return null;
}

export function emitMultiWindowPayloadExpr(op: PluginEffectOp, fns: PluginPayloadFns): string | null {
  if (op.command === "open" && op.args.length >= 9) {
    return `format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)}, ${jsonString(fns, op.args[2]!)}, ${fns.valueExpr(op.args[3]!)}, ${fns.valueExpr(op.args[4]!)}, ${fns.valueExpr(op.args[5]!)}, ${fns.valueExpr(op.args[6]!)}, ${fns.valueExpr(op.args[7]!)}, ${fns.valueExpr(op.args[8]!)})`;
  }
  if ((op.command === "close" || op.command === "focus") && op.args.length >= 1) {
    return `format!("{{\\"label\\":{}}}", ${jsonString(fns, op.args[0]!)})`;
  }
  if (op.command === "navigate" && op.args.length >= 2) {
    return `format!("{{\\"label\\":{},\\"route\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (op.command === "set_title" && op.args.length >= 2) {
    return `format!("{{\\"label\\":{},\\"title\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (op.command === "set_size" && op.args.length >= 3) {
    return `format!("{{\\"label\\":{},\\"width\\":{},\\"height\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${fns.valueExpr(op.args[1]!)}, ${fns.valueExpr(op.args[2]!)})`;
  }
  if (op.command === "set_position" && op.args.length >= 3) {
    return `format!("{{\\"label\\":{},\\"x\\":{},\\"y\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${fns.valueExpr(op.args[1]!)}, ${fns.valueExpr(op.args[2]!)})`;
  }
  if (op.command === "set_visible" && op.args.length >= 2) {
    return `format!("{{\\"label\\":{},\\"value\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${fns.valueExpr(op.args[1]!)})`;
  }
  if (op.command === "set_always_on_top" && op.args.length >= 2) {
    return `format!("{{\\"label\\":{},\\"value\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${fns.valueExpr(op.args[1]!)})`;
  }
  if (op.command === "broadcast" && op.args.length >= 3) {
    return `format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)}, ${jsonString(fns, op.args[2]!)})`;
  }
  if (op.command === "send_message" && op.args.length >= 4) {
    return `format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)}, ${jsonString(fns, op.args[2]!)}, ${jsonString(fns, op.args[3]!)})`;
  }
  return null;
}

export function emitSecretStorePayloadExpr(op: PluginEffectOp, fns: PluginPayloadFns): string | null {
  if (op.command === "set" && op.args.length >= 2) {
    return `format!("{{\\"key\\":{},\\"value\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (
    (op.command === "get" || op.command === "has" || op.command === "delete") &&
    op.args.length >= 1
  ) {
    return `format!("{{\\"key\\":{}}}", ${jsonString(fns, op.args[0]!)})`;
  }
  return null;
}

export function emitAutostartPayloadExpr(op: PluginEffectOp): string | null {
  if (
    (op.command === "enable" ||
      op.command === "disable" ||
      op.command === "toggle" ||
      op.command === "query") &&
    op.args.length === 0
  ) {
    return '"{}".to_string()';
  }
  return null;
}

export function emitUpdaterPayloadExpr(op: PluginEffectOp, fns: PluginPayloadFns): string | null {
  if ((op.command === "check" || op.command === "check_and_install") && op.args.length === 0) {
    return '"{}".to_string()';
  }
  if (op.command === "download_and_install") {
    if (op.args.length === 0) return "String::new()";
    if (op.args.length === 1) return fns.asString(op.args[0]!);
  }
  return null;
}

function nullableJsonString(fns: PluginPayloadFns, arg: EffectArgExpr): string {
  if (arg.kind === "string" && arg.value === "") return `"null"`;
  return jsonString(fns, arg);
}

export function emitDialogPayloadExpr(op: PluginEffectOp, fns: PluginPayloadFns): string | null {
  if (op.command === "message") {
    if (op.args.length === 0) return '"{}".to_string()';
    if (op.args.length === 1) {
      return `format!("{{\\"title\\":{}}}", ${jsonString(fns, op.args[0]!)})`;
    }
    if (op.args.length === 2) {
      return `format!("{{\\"title\\":{},\\"description\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
    }
    if (op.args.length === 3) {
      return `format!("{{\\"title\\":{},\\"description\\":{},\\"level\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)}, ${jsonString(fns, op.args[2]!)})`;
    }
    return `format!("{{\\"title\\":{},\\"description\\":{},\\"level\\":{},\\"buttons\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)}, ${jsonString(fns, op.args[2]!)}, ${jsonString(fns, op.args[3]!)})`;
  }
  if (
    op.command === "pick_file" ||
    op.command === "pick_files" ||
    op.command === "pick_folder" ||
    op.command === "save_file"
  ) {
    if (op.args.length === 0) return '"{}".to_string()';
    if (op.args.length === 1) {
      return `format!("{{\\"title\\":{}}}", ${nullableJsonString(fns, op.args[0]!)})`;
    }
    if (op.args.length === 2) {
      return `format!("{{\\"title\\":{},\\"directory\\":{}}}", ${nullableJsonString(fns, op.args[0]!)}, ${nullableJsonString(fns, op.args[1]!)})`;
    }
    return `format!("{{\\"title\\":{},\\"directory\\":{},\\"fileName\\":{}}}", ${nullableJsonString(fns, op.args[0]!)}, ${nullableJsonString(fns, op.args[1]!)}, ${nullableJsonString(fns, op.args[2]!)})`;
  }
  if (op.args.length === 0) return '"{}".to_string()';
  return null;
}

export function emitPluginPayloadExpr(op: PluginEffectOp, fns: PluginPayloadFns): string {
  if (op.plugin === "i18n") {
    const i18nExpr = emitI18nPayloadExpr(op, fns);
    if (i18nExpr !== null) return i18nExpr;
  }
  if (op.plugin === "multi-window") {
    const windowExpr = emitMultiWindowPayloadExpr(op, fns);
    if (windowExpr !== null) return windowExpr;
  }
  if (op.plugin === "secret-store") {
    const secretExpr = emitSecretStorePayloadExpr(op, fns);
    if (secretExpr !== null) return secretExpr;
  }
  if (op.plugin === "autostart") {
    const autostartExpr = emitAutostartPayloadExpr(op);
    if (autostartExpr !== null) return autostartExpr;
  }
  if (op.plugin === "updater") {
    const updaterExpr = emitUpdaterPayloadExpr(op, fns);
    if (updaterExpr !== null) return updaterExpr;
  }
  if (op.plugin === "notification" && op.command === "send") {
    if (op.args.length === 0) return '"{}".to_string()';
    if (op.args.length === 1) {
      return `format!("{{\\"title\\":{}}}", ${jsonString(fns, op.args[0]!)})`;
    }
    return `format!("{{\\"title\\":{},\\"body\\":{}}}", ${jsonString(fns, op.args[0]!)}, ${jsonString(fns, op.args[1]!)})`;
  }
  if (op.plugin === "dialog") {
    const dialogExpr = emitDialogPayloadExpr(op, fns);
    if (dialogExpr !== null) return dialogExpr;
  }
  if (op.args.length === 0) return "String::new()";
  if (op.args.length === 1) return fns.asString(op.args[0]!);
  return `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((arg) => fns.formatArg(arg)).join(", ")})`;
}
