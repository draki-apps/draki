import {
  StaticEvalError,
  toPascalCase,
  type EffectArgExpr,
  type LocalStateDecl,
  type LocalStateOp,
  type LocalWidgetActionBinding,
} from "@draki/core";
import { assertIdent } from "../emit/primitives.ts";
import {
  emitSingleLocalOp,
  escapeRustString,
  formatFloat,
  preferredActionVariantName,
  sanitizeVariantSeed,
} from "./ops_emit.ts";

export { escapeRustString, formatFloat };

function formatSetterTemplate(template: string): string {
  return template
    .split("{}")
    .map((part) => part.replace(/\{/g, "{{").replace(/\}/g, "}}"))
    .join("{v}");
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
        return `${escapeRustString(arg.value)}.to_string()`;
      case "number":
        return Number.isInteger(arg.value) ? String(arg.value) : formatFloat(arg.value);
      case "boolean":
        return String(arg.value);
      case "state": {
        const field = assertIdent(arg.field, "state field");
        const decl = this.getDecl(field);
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
            return `self.${field}.clone()`;
          case "text_editor":
            return `self.${field}.text()`;
          case "string_list":
            return `self.${field}.join(",")`;
          case "bool":
          case "int":
          case "float":
            return `self.${field}.to_string()`;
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

    this.getDecl(targetField);
    const variantName = this.allocateVariantName(`Clipboard_${targetField}`);
    this.variants.push({
      variantName,
      payloadType: "Option<String>",
      bodyLines: ["if let Some(text) = v {", `    self.${targetField} = text;`, "}"],
      taskExprs: [],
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
      taskExprs: [],
    });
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

  public registerAction(ops: readonly LocalStateOp[]): string {
    const key = `action:${JSON.stringify(ops)}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const preferred = preferredActionVariantName(ops, this.variants.length);
    const variantName = this.allocateVariantName(preferred);
    const bodyLines: string[] = [];
    const taskExprs: string[] = [];
    const cb = {
      getDecl: (f: string) => this.getDecl(f),
      emitEffectArgExpr: (a: EffectArgExpr) => this.emitEffectArgExpr(a),
      emitEffectArgAsString: (a: EffectArgExpr) => this.emitEffectArgAsString(a),
      ensureClipboardReadVariant: (f: string) => this.ensureClipboardReadVariant(f),
      ensurePluginResultVariant: (f: string) => this.ensurePluginResultVariant(f),
      ensurePluginDispatchVariant: () => this.ensurePluginDispatchVariant(),
      messageType: this.messageType,
      markAsync: () => {
        this.hasAsyncOps = true;
      },
    };
    for (const op of ops) {
      const emitted = emitSingleLocalOp(op, cb);
      bodyLines.push(...emitted.bodyLines);
      if (emitted.taskExpr) taskExprs.push(emitted.taskExpr);
    }
    this.variants.push({ variantName, bodyLines, taskExprs });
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
    } else {
      throw new StaticEvalError(
        `State field "${fieldIdent}" (${decl.kind}) cannot be used directly as a payload setter.`,
      );
    }

    const variantName = this.allocateVariantName(
      hasTemplate ? `Format_${fieldIdent}` : `Set_${fieldIdent}`,
    );
    this.variants.push({ variantName, payloadType, bodyLines, taskExprs: [] });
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
