import {
  StaticEvalError,
  toPascalCase,
  type EffectArgExpr,
  type LocalStateDecl,
  type LocalStateOp,
  type LocalWidgetActionBinding,
} from "@draki/core";
import { escapeRustString, formatFloat } from "./emit/primitives.ts";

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
    const decl = this.declMap.get(field);
    if (!decl) {
      throw new StaticEvalError(`Action references unknown useUiState field "${field}".`);
    }
    return decl;
  }

  private emitEffectArgExpr(arg: EffectArgExpr): string {
    switch (arg.kind) {
      case "string":
        return `${escapeRustString(arg.value)}.to_string()`;
      case "number":
        return Number.isInteger(arg.value) ? String(arg.value) : formatFloat(arg.value);
      case "boolean":
        return String(arg.value);
      case "state": {
        const decl = this.getDecl(arg.field);
        if (decl.kind === "string" || decl.kind === "string_list") {
          return `self.${arg.field}.clone()`;
        }
        if (decl.kind === "text_editor") return `self.${arg.field}.text().to_string()`;
        return `self.${arg.field}.to_string()`;
      }
      case "param":
        this.updateParamSet.add(arg.name);
        return `param_${arg.name}.to_string()`;
      case "route_pathname":
        this.updateNeedsPathname = true;
        return `route_pathname.to_string()`;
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
        const decl = this.getDecl(arg.field);
        switch (decl.kind) {
          case "string":
          case "markdown_items":
          case "qr_data":
            return `self.${arg.field}.clone()`;
          case "text_editor":
            return `self.${arg.field}.text().to_string()`;
          case "string_list":
          case "combo_box":
            return `self.${arg.field}.join(",")`;
          case "bool":
          case "int":
          case "float":
          case "pane_grid":
            return `self.${arg.field}.to_string()`;
          default: {
            const _exhaustive: never = decl;
            throw new StaticEvalError(`Unsupported state kind: ${String(_exhaustive)}`);
          }
        }
      }
      case "param":
        this.updateParamSet.add(arg.name);
        return `param_${arg.name}.to_string()`;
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

  private emitPluginPayloadExpr(op: Extract<LocalStateOp, { op: "plugin_effect" }>): string {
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
    if (op.plugin === "multi-window") {
      if (op.command === "open" && op.args.length >= 9) {
        return `format!("{{\\"label\\":{},\\"route\\":{},\\"title\\":{},\\"width\\":{},\\"height\\":{},\\"decorations\\":{},\\"resizable\\":{},\\"alwaysOnTop\\":{},\\"focusIfExists\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!)}), ${this.emitEffectArgExpr(op.args[3]!)}, ${this.emitEffectArgExpr(op.args[4]!)}, ${this.emitEffectArgExpr(op.args[5]!)}, ${this.emitEffectArgExpr(op.args[6]!)}, ${this.emitEffectArgExpr(op.args[7]!)}, ${this.emitEffectArgExpr(op.args[8]!)})`;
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
      if (op.command === "broadcast" && op.args.length >= 3) {
        return `format!("{{\\"from\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!)}))`;
      }
      if (op.command === "send_message" && op.args.length >= 4) {
        return `format!("{{\\"from\\":{},\\"to\\":{},\\"topic\\":{},\\"payload\\":{}}}", super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[0]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[1]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[2]!)}), super::__draki_json_string(${this.emitEffectArgAsStrRef(op.args[3]!)}))`;
      }
    }
    if (op.args.length === 0) return "String::new()";
    if (op.args.length === 1) return this.emitEffectArgAsString(op.args[0]!);
    return `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((a) => this.emitEffectArgAsString(a)).join(", ")})`;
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

  private emitSingleOp(op: LocalStateOp): { bodyLines: string[]; effectExpr?: string } {
    switch (op.op) {
      case "set_bool":
        return { bodyLines: [`self.${op.field} = ${op.value};`] };
      case "toggle":
        return { bodyLines: [`self.${op.field} = !self.${op.field};`] };
      case "set_number": {
        const decl = this.getDecl(op.field);
        const lit = decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}`;
        return { bodyLines: [`self.${op.field} = ${lit};`] };
      }
      case "inc": {
        const decl = this.getDecl(op.field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        return { bodyLines: [`self.${op.field} += ${lit};`] };
      }
      case "dec": {
        const decl = this.getDecl(op.field);
        const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
        return { bodyLines: [`self.${op.field} -= ${lit};`] };
      }
      case "set_string":
        return { bodyLines: [`self.${op.field} = ${escapeRustString(op.value)}.to_string();`] };
      case "clear_string":
        return { bodyLines: [`self.${op.field}.clear();`] };
      case "cycle_string": {
        const list = op.options.map(escapeRustString).join(", ");
        return {
          bodyLines: [
            `let options: &[&str] = &[${list}];`,
            `let next_idx = options.iter().position(|&s| s == self.${op.field}.as_str()).map_or(0, |i| (i + 1) % options.len());`,
            `self.${op.field} = options[next_idx].to_string();`,
          ],
        };
      }
      case "push_literal":
        return {
          bodyLines: [`self.${op.field}.push(${escapeRustString(op.value)}.to_string());`],
        };
      case "push_from": {
        const lines: string[] = [];
        if (op.trim) {
          lines.push(`let trimmed = self.${op.source_field}.trim();`);
          if (op.skip_empty) {
            lines.push("if !trimmed.is_empty() {");
            lines.push(`    self.${op.field}.push(trimmed.to_string());`);
            lines.push("}");
          } else {
            lines.push(`self.${op.field}.push(trimmed.to_string());`);
          }
        } else {
          lines.push(`self.${op.field}.push(self.${op.source_field}.clone());`);
        }
        return { bodyLines: lines };
      }
      case "clear_list":
        return { bodyLines: [`self.${op.field}.clear();`] };
      case "remove_at": {
        if (op.index_literal !== undefined) {
          const idx = Math.max(0, Math.trunc(op.index_literal));
          return {
            bodyLines: [
              `if ${idx} < self.${op.field}.len() {`,
              `    self.${op.field}.remove(${idx});`,
              "}",
            ],
          };
        }
        throw new StaticEvalError(
          `Indexed removeAt(idx) on "${op.field}" cannot be batched inside a unit action.`,
        );
      }
      case "clipboard_write": {
        this.hasAsyncOps = true;
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::ClipboardWrite(${this.emitEffectArgExpr(op.value)})`,
        };
      }
      case "clipboard_read": {
        this.hasAsyncOps = true;
        const variant = this.ensureClipboardReadVariant(op.target_field);
        return {
          bodyLines: [],
          effectExpr: `super::GpuiEffect::ClipboardRead(Box::new(${this.messageType}::${variant}))`,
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
          effectExpr: `super::GpuiEffect::PluginEffect { event: draki_gpui_core::PluginEvent::new(${escapeRustString(op.plugin)}, ${escapeRustString(op.command)}, ${payloadExpr}), on_result: ${onResultExpr} }`,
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
    const key = `setter:${field}:${formatTemplate ?? ""}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const decl = this.getDecl(field);
    let payloadType: string;
    let bodyLines: string[];

    if (decl.kind === "bool") {
      payloadType = "bool";
      bodyLines = [`self.${field} = v;`];
    } else if (decl.kind === "float") {
      payloadType = "f32";
      bodyLines = [`self.${field} = v;`];
    } else if (decl.kind === "int") {
      payloadType = "i32";
      bodyLines = [`self.${field} = v;`];
    } else if (decl.kind === "string") {
      payloadType = "String";
      bodyLines = formatTemplate
        ? [`self.${field} = format!(${escapeRustString(formatTemplate.replace("{}", "{v}"))});`]
        : [`self.${field} = v;`];
    } else if (decl.kind === "text_editor") {
      payloadType = "String";
      bodyLines = [`self.${field}.set_text(v);`];
    } else {
      throw new StaticEvalError(
        `State field "${field}" (${decl.kind}) cannot be used directly as a payload setter.`,
      );
    }

    const variantName = this.allocateVariantName(
      formatTemplate ? `Format_${field}` : `Set_${field}`,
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
    const key = `widget:${widgetKind}:${field}:${syncMarkdownField ?? ""}:${dirtyField ?? ""}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    if (widgetKind === "pane_grid_resize") {
      const variantName = this.allocateVariantName(`Resize_${field}`);
      this.variants.push({
        variantName,
        payloadType: "f32",
        bodyLines: [`self.${field} = v.clamp(0.1, 0.9);`],
        effectExprs: [],
      });
      this.dedupKeyToVariant.set(key, variantName);
      return variantName;
    }

    if (widgetKind === "pane_grid_drag") {
      const variantName = this.allocateVariantName(`Drag_${field}`);
      this.variants.push({
        variantName,
        payloadType: "()",
        bodyLines: ["let _ = v;"],
        effectExprs: [],
      });
      this.dedupKeyToVariant.set(key, variantName);
      return variantName;
    }

    const variantName = this.allocateVariantName(`Edit_${field}`);
    const bodyLines = [
      `self.${field}.set_text(v);`,
      ...(syncMarkdownField
        ? [`self.${syncMarkdownField} = self.${field}.text().to_string();`]
        : []),
      ...(dirtyField ? [`self.${dirtyField} = true;`] : []),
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
    const key = `remove_at_idx:${field}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    this.getDecl(field);
    const variantName = this.allocateVariantName(`Remove_${field}`);
    this.variants.push({
      variantName,
      payloadType: "usize",
      bodyLines: [`if v < self.${field}.len() {`, `    self.${field}.remove(v);`, "}"],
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
  const fields: string[] = [];
  const defaults: string[] = [];

  for (const decl of collector.decls) {
    switch (decl.kind) {
      case "bool":
        fields.push(`    pub ${decl.id}: bool,`);
        defaults.push(`            ${decl.id}: ${decl.initial},`);
        break;
      case "int":
        fields.push(`    pub ${decl.id}: i32,`);
        defaults.push(`            ${decl.id}: ${Math.round(decl.initial)},`);
        break;
      case "float":
        fields.push(`    pub ${decl.id}: f32,`);
        defaults.push(`            ${decl.id}: ${formatFloat(decl.initial)},`);
        break;
      case "string":
        fields.push(`    pub ${decl.id}: String,`);
        defaults.push(`            ${decl.id}: ${escapeRustString(decl.initial)}.to_string(),`);
        break;
      case "string_list": {
        fields.push(`    pub ${decl.id}: Vec<String>,`);
        const items = decl.initial.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
        defaults.push(`            ${decl.id}: vec![${items}],`);
        break;
      }
      case "markdown_items":
        fields.push(`    pub ${decl.id}: String,`);
        defaults.push(`            ${decl.id}: ${escapeRustString(decl.source)}.to_string(),`);
        break;
      case "qr_data":
        fields.push(`    pub ${decl.id}: String,`);
        defaults.push(`            ${decl.id}: ${escapeRustString(decl.payload)}.to_string(),`);
        break;
      case "text_editor":
        fields.push(`    pub ${decl.id}: draki_gpui_core::TextBuffer,`);
        defaults.push(
          `            ${decl.id}: draki_gpui_core::TextBuffer::with_text(${escapeRustString(decl.initial)}),`,
        );
        break;
      case "combo_box": {
        fields.push(`    pub ${decl.id}: Vec<String>,`);
        const items = decl.options.map((s) => `${escapeRustString(s)}.to_string()`).join(", ");
        defaults.push(`            ${decl.id}: vec![${items}],`);
        break;
      }
      case "pane_grid":
        fields.push(`    pub ${decl.id}: f32,`);
        defaults.push(`            ${decl.id}: ${formatFloat(decl.ratio)},`);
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
      `    pub enum ${messageType} {`,
      ...collector.variants.map((v) =>
        v.payloadType ? `        ${v.variantName}(${v.payloadType}),` : `        ${v.variantName},`,
      ),
      "    }",
    );

    const arms: string[] = [];
    for (const v of collector.variants) {
      const pat = v.payloadType
        ? `${messageType}::${v.variantName}(v)`
        : `${messageType}::${v.variantName}`;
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
      `msg: ${messageType}`,
      ...updateParams.map((p) => `param_${p}: &str`),
      ...(updateNeedsPathname ? ["route_pathname: &str"] : []),
    ];
    const updateSig = collector.hasAsyncOps
      ? `        pub fn update(${updateArgs.join(", ")}) -> super::GpuiEffect<${messageType}> {`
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
    `pub mod ${moduleName} {`,
    `    #[derive(Debug${canDeriveDefault ? ", Default" : ""})]`,
    `    pub struct ${stateType} {`,
    ...fields.map((f) => `    ${f}`),
    "    }",
    ...(canDeriveDefault
      ? []
      : [
          "",
          `    impl Default for ${stateType} {`,
          "        fn default() -> Self {",
          "            Self {",
          ...defaults.map((d) => `    ${d}`),
          "            }",
          "        }",
          "    }",
        ]),
    ...(hasMsg
      ? ["", ...msgEnumLines, "", `    impl ${stateType} {`, ...implMethods, "    }"]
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
