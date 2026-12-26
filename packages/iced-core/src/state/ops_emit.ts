import {
  StaticEvalError,
  type EffectArgExpr,
  type LocalStateDecl,
  type LocalStateOp,
} from "@draki/core";

export function escapeRustString(str: string): string {
  return JSON.stringify(str);
}

export function formatFloat(n: number): string {
  return Number.isInteger(n) ? `${n}.0_f32` : `${n}_f32`;
}

export interface OpEmitCallbacks {
  getDecl(field: string): LocalStateDecl;
  emitEffectArgExpr(arg: EffectArgExpr): string;
  emitEffectArgAsString(arg: EffectArgExpr): string;
  ensureClipboardReadVariant(targetField: string): string;
  ensurePluginResultVariant(targetField: string): string;
  ensurePluginDispatchVariant(): string;
  messageType: string;
  markAsync(): void;
}

export function emitSingleLocalOp(
  op: LocalStateOp,
  cb: OpEmitCallbacks,
): { bodyLines: string[]; taskExpr?: string } {
  switch (op.op) {
    case "set_bool":
      return { bodyLines: [`self.${op.field} = ${op.value};`] };
    case "toggle":
      return { bodyLines: [`self.${op.field} = !self.${op.field};`] };
    case "set_number": {
      const decl = cb.getDecl(op.field);
      const lit = decl.kind === "float" ? formatFloat(op.value) : `${Math.round(op.value)}`;
      return { bodyLines: [`self.${op.field} = ${lit};`] };
    }
    case "inc": {
      const decl = cb.getDecl(op.field);
      const lit = decl.kind === "float" ? formatFloat(op.by) : `${Math.round(op.by)}`;
      return { bodyLines: [`self.${op.field} += ${lit};`] };
    }
    case "dec": {
      const decl = cb.getDecl(op.field);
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
      cb.markAsync();
      return {
        bodyLines: [],
        taskExpr: `iced::clipboard::write(${cb.emitEffectArgExpr(op.value)})`,
      };
    }
    case "clipboard_read": {
      cb.markAsync();
      const variant = cb.ensureClipboardReadVariant(op.target_field);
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
      if (op.target_field) {
        cb.ensurePluginResultVariant(op.target_field);
      }
      const payloadExpr =
        op.args.length === 0
          ? "String::new()"
          : op.args.length === 1
            ? cb.emitEffectArgAsString(op.args[0]!)
            : `format!(${escapeRustString(op.args.map(() => "{}").join("\n"))}, ${op.args.map((a) => cb.emitEffectArgAsString(a)).join(", ")})`;
      return {
        bodyLines: [],
        taskExpr: `iced::Task::done(${cb.messageType}::${dispatchVariant}(draki_runtime::PluginEvent::new(${escapeRustString(op.plugin)}, ${escapeRustString(op.command)}, ${payloadExpr})))`,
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
      case "toggle": return `Toggle_${only.field}`;
      case "inc": return `Inc_${only.field}`;
      case "dec": return `Dec_${only.field}`;
      case "clear_list":
      case "clear_string": return `Clear_${only.field}`;
      case "cycle_string": return `Cycle_${only.field}`;
      case "set_bool":
      case "set_number":
      case "set_string": return `Set_${only.field}`;
      case "push_literal":
      case "push_from": return `Push_${only.field}`;
      case "remove_at": return `Remove_${only.field}`;
      case "clipboard_write": return "Clipboard_write";
      case "clipboard_read": return `Clipboard_read_${only.target_field}`;
      case "widget_focus": return `Focus_${only.target_id}`;
      case "widget_focus_next": return "Focus_next";
      case "widget_focus_previous": return "Focus_previous";
      case "widget_snap_to_end": return `Snap_end_${only.target_id}`;
      case "plugin_effect": return `Plugin_${only.plugin}_${only.command}`;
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
    return `Batch_${label}`;
  }
  return `Action${fallbackIdx}`;
}
