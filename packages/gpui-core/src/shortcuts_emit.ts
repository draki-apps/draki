import type { IrShortcutDecl, ParsedShortcutSpec } from "@draki/core";
import { emitAppMessageExpr } from "./emit/actions.ts";
import type { EmitViewContext } from "./emit/context.ts";
import { emitBoolExpr } from "./emit/messages.ts";

/** Emits a `const`-compatible `draki_runtime::shortcut::ShortcutBinding::new(...)` expression. */
export function emitGpuiShortcutBindingConst(decl: IrShortcutDecl): string {
  const k: ParsedShortcutSpec = decl.keys;
  const modParts: string[] = [];
  if (k.ctrl) modParts.push("draki_runtime::shortcut::ShortcutModifiers::CONTROL");
  if (k.shift) modParts.push("draki_runtime::shortcut::ShortcutModifiers::SHIFT");
  if (k.alt) modParts.push("draki_runtime::shortcut::ShortcutModifiers::ALT");
  if (k.meta) modParts.push("draki_runtime::shortcut::ShortcutModifiers::META");

  const modsExpr =
    modParts.length === 0
      ? "draki_runtime::shortcut::ShortcutModifiers::NONE"
      : modParts.reduce((acc, next) => `${acc}.union(${next})`);

  return `draki_runtime::shortcut::ShortcutBinding::new(${modsExpr}, ${k.cmd_or_ctrl}, draki_runtime::shortcut::KeyCode::${k.key}, ${Boolean(decl.allow_in_input)}, ${Boolean(decl.repeat)})`;
}

/**
 * Emits LIFO shortcut guard checks grouped one block per shortcut declaration.
 * Later declarations (e.g. modals/overlays rendered after base page content) take precedence.
 */
export function emitGpuiUnitShortcutCheckBlocks(
  decls: readonly IrShortcutDecl[] | undefined,
  ctx: EmitViewContext,
  indent = "                ",
): string[][] {
  if (!decls || decls.length === 0) return [];
  const blocks: string[][] = [];
  for (let i = decls.length - 1; i >= 0; i--) {
    const decl = decls[i]!;
    const bindingExpr = emitGpuiShortcutBindingConst(decl);
    const msgExpr = emitAppMessageExpr(decl.action, "Shortcut", decl.keys.raw, ctx);
    const condParts = [`${bindingExpr}.matches_event(event, input_focused)`];
    if (decl.when) {
      condParts.push(`(${emitBoolExpr(decl.when, ctx, "when")})`);
    }
    blocks.push([
      `${indent}if ${condParts.join(" && ")} {`,
      `${indent}    return Some(${msgExpr});`,
      `${indent}}`,
    ]);
  }
  return blocks;
}

/**
 * Emits LIFO shortcut guard checks for a GPUI page, layout, or parallel slot unit.
 * Later declarations (e.g. modals/overlays rendered after base page content) take precedence.
 */
export function emitGpuiUnitShortcutChecks(
  decls: readonly IrShortcutDecl[] | undefined,
  ctx: EmitViewContext,
  indent = "                ",
): string[] {
  return emitGpuiUnitShortcutCheckBlocks(decls, ctx, indent).flat();
}

/**
 * Emits LIFO capture-phase eligibility checks (`Some(true)` for `allow_in_input: true`,
 * `Some(false)` for `allow_in_input: false`) matching [`emitGpuiUnitShortcutChecks`] order.
 */
export function emitGpuiUnitShortcutCaptureChecks(
  decls: readonly IrShortcutDecl[] | undefined,
  ctx: EmitViewContext,
  indent = "                ",
): string[] {
  if (!decls || decls.length === 0) return [];
  const lines: string[] = [];
  for (let i = decls.length - 1; i >= 0; i--) {
    const decl = decls[i]!;
    const bindingExpr = emitGpuiShortcutBindingConst(decl);
    const condParts = [`${bindingExpr}.matches_event(event, input_focused)`];
    if (decl.when) {
      condParts.push(`(${emitBoolExpr(decl.when, ctx, "when")})`);
    }
    lines.push(`${indent}if ${condParts.join(" && ")} {`);
    lines.push(`${indent}    return Some(${Boolean(decl.allow_in_input)});`);
    lines.push(`${indent}}`);
  }
  return lines;
}
