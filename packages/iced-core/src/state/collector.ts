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

function formatSetterTemplate(template: string, varName = "v"): string {
  return template
    .split("{}")
    .map((part) => part.replace(/\{/g, "{{").replace(/\}/g, "}}"))
    .join(`{${varName}}`);
}

export interface LocalActionRuntimeSpec {
  indexVars: string[];
  setExprOps: Array<Extract<LocalStateOp, { op: "set_expr" }>>;
}

export function collectLocalActionRuntimeSpec(
  ops: readonly LocalStateOp[],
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
  const setExprOps: Array<Extract<LocalStateOp, { op: "set_expr" }>> = [];

  for (const op of ops) {
    if (op.op === "remove_at") {
      addIdx(op.scope_index_var);
      addIdx(op.index_var);
    } else if (op.op === "push_from") {
      addIdx(op.index_var);
      addIdx(op.source_index_var);
    } else if (op.op === "set_expr") {
      addIdx(op.index_var);
      setExprOps.push(op);
    } else if (op.op === "clipboard_write") {
      if (op.value.kind === "state") addIdx(op.value.index_var);
    } else if (op.op === "plugin_effect") {
      for (const arg of op.args) {
        if (arg.kind === "state") addIdx(arg.index_var);
      }
    } else if ("index_var" in op) {
      addIdx(op.index_var);
    }
  }

  return { indexVars, setExprOps };
}

function normalizeOpForDedup(
  op: LocalStateOp,
  idxSlot: ReadonlyMap<string, string>,
  nextSetExprSlot: () => string,
): unknown {
  const normIdx = (v?: string) => (v !== undefined ? (idxSlot.get(v) ?? v) : undefined);
  const normEffectArg = (a: EffectArgExpr): unknown =>
    a.kind === "state" && a.index_var !== undefined
      ? { ...a, index_var: normIdx(a.index_var) }
      : a;
  switch (op.op) {
    case "set_expr":
      return {
        op: "set_expr",
        field: op.field,
        value_kind: op.value_kind,
        expr: nextSetExprSlot(),
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
      };
    case "remove_at":
      return {
        ...op,
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.scope_index_var !== undefined
          ? { scope_index_var: normIdx(op.scope_index_var) }
          : {}),
      };
    case "push_from":
      return {
        ...op,
        ...(op.index_var !== undefined ? { index_var: normIdx(op.index_var) } : {}),
        ...(op.source_index_var !== undefined
          ? { source_index_var: normIdx(op.source_index_var) }
          : {}),
      };
    case "clipboard_write":
      return { ...op, value: normEffectArg(op.value) };
    case "plugin_effect":
      return { ...op, args: op.args.map(normEffectArg) };
    default:
      return "index_var" in op && op.index_var !== undefined
        ? { ...op, index_var: normIdx(op.index_var) }
        : op;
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
        const isScoped =
          arg.index_var !== undefined &&
          "scoped_by_index" in decl &&
          decl.scoped_by_index === true;
        if (isScoped) {
          const idxParam = idxParamMap?.get(arg.index_var!);
          if (!idxParam) {
            throw new StaticEvalError(
              `Missing index parameter for scoped state "${field}" in effect argument.`,
            );
          }
          if (decl.kind === "string") {
            return `self.${field}.get(&${idxParam}).cloned().unwrap_or_else(|| ${escapeRustString(decl.initial)}.to_string())`;
          }
          if (decl.kind === "string_list") {
            const items = decl.initial
              .map((s) => `${escapeRustString(s)}.to_string()`)
              .join(", ");
            return `self.${field}.get(&${idxParam}).cloned().unwrap_or_else(|| vec![${items}])`;
          }
          if (decl.kind === "bool") {
            return `self.${field}.get(&${idxParam}).copied().unwrap_or(${decl.initial})`;
          }
          if (decl.kind === "int") {
            return `self.${field}.get(&${idxParam}).copied().unwrap_or(${Math.round(decl.initial)}_i32)`;
          }
          if (decl.kind === "float") {
            return `self.${field}.get(&${idxParam}).copied().unwrap_or(${formatFloat(decl.initial)})`;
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
        const isScoped =
          arg.index_var !== undefined &&
          "scoped_by_index" in decl &&
          decl.scoped_by_index === true;
        if (isScoped) {
          const idxParam = idxParamMap?.get(arg.index_var!);
          if (!idxParam) {
            throw new StaticEvalError(
              `Missing index parameter for scoped state "${field}" in effect argument.`,
            );
          }
          if (decl.kind === "string") {
            return `self.${field}.get(&${idxParam}).cloned().unwrap_or_else(|| ${escapeRustString(decl.initial)}.to_string())`;
          }
          if (decl.kind === "string_list") {
            return `self.${field}.get(&${idxParam}).map(|v| v.join(",")).unwrap_or_else(|| ${escapeRustString(decl.initial.join(","))}.to_string())`;
          }
          if (decl.kind === "bool") {
            return `self.${field}.get(&${idxParam}).copied().unwrap_or(${decl.initial}).to_string()`;
          }
          if (decl.kind === "int") {
            return `self.${field}.get(&${idxParam}).copied().unwrap_or(${Math.round(decl.initial)}_i32).to_string()`;
          }
          if (decl.kind === "float") {
            return `self.${field}.get(&${idxParam}).copied().unwrap_or(${formatFloat(decl.initial)}).to_string()`;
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
    const spec = collectLocalActionRuntimeSpec(ops);
    const totalPayloads = spec.indexVars.length + spec.setExprOps.length;
    const idxSlot = new Map<string, string>();
    const idxParamMap = new Map<string, string>();
    spec.indexVars.forEach((varName, i) => {
      idxSlot.set(varName, `$idx${i}`);
      idxParamMap.set(varName, totalPayloads === 1 ? "v" : `v${i}`);
    });
    let dedupSetExprIdx = 0;
    const normalizedOps = ops.map((op) =>
      normalizeOpForDedup(op, idxSlot, () => `$arg${dedupSetExprIdx++}`),
    );
    const key = `action:${JSON.stringify(normalizedOps)}`;
    const existing = this.dedupKeyToVariant.get(key);
    if (existing) return existing;

    const payloadTypes: string[] = [];
    for (let i = 0; i < spec.indexVars.length; i++) {
      payloadTypes.push("usize");
    }
    for (const setOp of spec.setExprOps) {
      const decl = this.getDecl(setOp.field);
      if (decl.kind === "bool") payloadTypes.push("bool");
      else if (decl.kind === "int") payloadTypes.push("i32");
      else if (decl.kind === "float") payloadTypes.push("f32");
      else if (decl.kind === "string") payloadTypes.push("String");
      else {
        throw new StaticEvalError(
          `Dynamic setter on state field "${decl.id}" (${decl.kind}) is not supported.`,
        );
      }
    }

    let nextSetExprOffset = 0;
    const preferred = preferredActionVariantName(ops, this.variants.length);
    const variantName = this.allocateVariantName(preferred);
    const bodyLines: string[] = [];
    const taskExprs: string[] = [];
    const cb = {
      getDecl: (f: string) => this.getDecl(f),
      emitEffectArgExpr: (a: EffectArgExpr) => this.emitEffectArgExpr(a, idxParamMap),
      emitEffectArgAsString: (a: EffectArgExpr) => this.emitEffectArgAsString(a, idxParamMap),
      ensureClipboardReadVariant: (f: string) => this.ensureClipboardReadVariant(f),
      ensurePluginResultVariant: (f: string) => this.ensurePluginResultVariant(f),
      ensurePluginDispatchVariant: () => this.ensurePluginDispatchVariant(),
      resolveIndexParam: (indexVar: string) => {
        const param = idxParamMap.get(indexVar);
        if (!param) {
          throw new StaticEvalError(`Unresolved loop index parameter "${indexVar}".`);
        }
        return param;
      },
      nextSetExprParam: () => {
        const slot = spec.indexVars.length + nextSetExprOffset++;
        return totalPayloads === 1 ? "v" : `v${slot}`;
      },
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
    scoped = false,
  ): string {
    const fieldIdent = assertIdent(field, "state field");
    const decl = this.getDecl(fieldIdent);
    const isScoped =
      scoped || ("scoped_by_index" in decl && decl.scoped_by_index === true);
    const hasTemplate = formatTemplate !== undefined;
    const scopeTag = isScoped ? ":scoped" : "";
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
