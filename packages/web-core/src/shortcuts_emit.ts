import type { IrShortcutDecl, ParsedShortcutSpec } from "@draki/core";
import { emitAppMessageExpr } from "./emit/actions.ts";
import type { EmitViewContext } from "./emit/context.ts";
import { emitBoolExpr } from "./emit/messages.ts";
import { assertIdent } from "./emit/primitives.ts";

const SHORTCUT_NS = "draki_web_core::draki_runtime::shortcut";

/** Emits a `const`-compatible `ShortcutBinding::new(...)` expression. */
export function emitWebShortcutBindingConst(decl: IrShortcutDecl): string {
  const k: ParsedShortcutSpec = decl.keys;
  const keyIdent = assertIdent(k.key, "shortcut key");
  const modParts: string[] = [];
  if (k.ctrl) modParts.push(`${SHORTCUT_NS}::ShortcutModifiers::CONTROL`);
  if (k.shift) modParts.push(`${SHORTCUT_NS}::ShortcutModifiers::SHIFT`);
  if (k.alt) modParts.push(`${SHORTCUT_NS}::ShortcutModifiers::ALT`);
  if (k.meta) modParts.push(`${SHORTCUT_NS}::ShortcutModifiers::META`);

  const modsExpr =
    modParts.length === 0
      ? `${SHORTCUT_NS}::ShortcutModifiers::NONE`
      : modParts.reduce((acc, next) => `${acc}.union(${next})`);

  return `${SHORTCUT_NS}::ShortcutBinding::new(${modsExpr}, ${k.cmd_or_ctrl}, ${SHORTCUT_NS}::KeyCode::${keyIdent}, ${Boolean(decl.allow_in_input)}, ${Boolean(decl.repeat)})`;
}

/**
 * Emits LIFO shortcut guard checks for a Web page, layout, boundary, or parallel slot unit.
 * Later declarations (e.g. modals/overlays rendered after base page content) take precedence.
 */
export function emitWebUnitShortcutChecks(
  decls: readonly IrShortcutDecl[] | undefined,
  ctx: EmitViewContext,
  indent = "                ",
): string[] {
  if (!decls || decls.length === 0) return [];
  const lines: string[] = [];
  for (let i = decls.length - 1; i >= 0; i--) {
    const decl = decls[i]!;
    const bindingExpr = emitWebShortcutBindingConst(decl);
    const msgExpr = emitAppMessageExpr(decl.action, "Shortcut", decl.keys.raw, ctx);
    const condParts = [`${bindingExpr}.matches_event(event, focused_in_input)`];
    if (decl.when) {
      condParts.push(`(${emitBoolExpr(decl.when, ctx, "when")})`);
    }
    lines.push(`${indent}if ${condParts.join(" && ")} {`);
    lines.push(`${indent}    return Some(${msgExpr});`);
    lines.push(`${indent}}`);
  }
  return lines;
}
