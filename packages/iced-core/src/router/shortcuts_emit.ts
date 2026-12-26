import type { IrShortcutDecl, ParsedShortcutSpec } from "@draki/core";
import { emitDirectAppMessageExpr } from "../emit/actions.ts";
import type { EmitViewContext } from "../emit/context.ts";
import { emitBoolExpr } from "../emit/messages.ts";

/** Emits a `const`-compatible `draki_runtime::shortcut::ShortcutBinding::new(...)` expression. */
export function emitShortcutBindingConst(decl: IrShortcutDecl): string {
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
 * Emits LIFO shortcut guard checks for a page, layout, or parallel slot unit.
 * Later declarations (e.g. modals/overlays rendered after base page content) take precedence.
 */
export function emitUnitShortcutChecks(
  decls: readonly IrShortcutDecl[] | undefined,
  ctx: EmitViewContext,
  appMsgVariant?: string,
  indent = "        ",
): string[] {
  if (!decls || decls.length === 0) return [];
  const lines: string[] = [];
  for (let i = decls.length - 1; i >= 0; i--) {
    const decl = decls[i]!;
    const bindingExpr = emitShortcutBindingConst(decl);
    const msgExpr = emitDirectAppMessageExpr(
      decl.action,
      "Shortcut",
      decl.keys.raw,
      ctx,
      appMsgVariant,
    );
    const condParts = [`${bindingExpr}.matches_event(event, input_focused)`];
    if (decl.when) {
      condParts.push(`(${emitBoolExpr(decl.when, ctx, "when")})`);
    }
    lines.push(`${indent}if ${condParts.join(" && ")} {`);
    lines.push(`${indent}    return Some(${msgExpr});`);
    lines.push(`${indent}}`);
  }
  return lines;
}

/**
 * Emits the pure-`iced` keyboard-to-`ShortcutKeyEvent` mapper and declared shortcut filter table.
 * Requires zero extra Cargo features or `draki-iced-core` dependency.
 */
export function emitIcedShortcutHelpers(allShortcuts: readonly IrShortcutDecl[]): string[] {
  const bindingConsts = allShortcuts.map((decl) => `    ${emitShortcutBindingConst(decl)},`);
  return [
    "#[allow(dead_code)]",
    "const DRAKI_DECLARED_SHORTCUTS: &[draki_runtime::shortcut::ShortcutBinding] = &[",
    ...bindingConsts,
    "];",
    "",
    "#[allow(dead_code)]",
    "fn __draki_iced_modifiers(modifiers: iced::keyboard::Modifiers) -> draki_runtime::shortcut::ShortcutModifiers {",
    "    let mut out = draki_runtime::shortcut::ShortcutModifiers::NONE;",
    "    if modifiers.control() {",
    "        out.insert(draki_runtime::shortcut::ShortcutModifiers::CONTROL);",
    "    }",
    "    if modifiers.shift() {",
    "        out.insert(draki_runtime::shortcut::ShortcutModifiers::SHIFT);",
    "    }",
    "    if modifiers.alt() {",
    "        out.insert(draki_runtime::shortcut::ShortcutModifiers::ALT);",
    "    }",
    "    if modifiers.logo() {",
    "        out.insert(draki_runtime::shortcut::ShortcutModifiers::META);",
    "    }",
    "    out",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_iced_physical_to_code(physical: iced::keyboard::key::Physical) -> Option<draki_runtime::shortcut::KeyCode> {",
    "    use draki_runtime::shortcut::KeyCode;",
    "    use iced::keyboard::key::{Code, Physical};",
    "    let Physical::Code(code) = physical else {",
    "        return None;",
    "    };",
    "    match code {",
    "        Code::KeyA => Some(KeyCode::KeyA),",
    "        Code::KeyB => Some(KeyCode::KeyB),",
    "        Code::KeyC => Some(KeyCode::KeyC),",
    "        Code::KeyD => Some(KeyCode::KeyD),",
    "        Code::KeyE => Some(KeyCode::KeyE),",
    "        Code::KeyF => Some(KeyCode::KeyF),",
    "        Code::KeyG => Some(KeyCode::KeyG),",
    "        Code::KeyH => Some(KeyCode::KeyH),",
    "        Code::KeyI => Some(KeyCode::KeyI),",
    "        Code::KeyJ => Some(KeyCode::KeyJ),",
    "        Code::KeyK => Some(KeyCode::KeyK),",
    "        Code::KeyL => Some(KeyCode::KeyL),",
    "        Code::KeyM => Some(KeyCode::KeyM),",
    "        Code::KeyN => Some(KeyCode::KeyN),",
    "        Code::KeyO => Some(KeyCode::KeyO),",
    "        Code::KeyP => Some(KeyCode::KeyP),",
    "        Code::KeyQ => Some(KeyCode::KeyQ),",
    "        Code::KeyR => Some(KeyCode::KeyR),",
    "        Code::KeyS => Some(KeyCode::KeyS),",
    "        Code::KeyT => Some(KeyCode::KeyT),",
    "        Code::KeyU => Some(KeyCode::KeyU),",
    "        Code::KeyV => Some(KeyCode::KeyV),",
    "        Code::KeyW => Some(KeyCode::KeyW),",
    "        Code::KeyX => Some(KeyCode::KeyX),",
    "        Code::KeyY => Some(KeyCode::KeyY),",
    "        Code::KeyZ => Some(KeyCode::KeyZ),",
    "        Code::Digit0 => Some(KeyCode::Digit0),",
    "        Code::Digit1 => Some(KeyCode::Digit1),",
    "        Code::Digit2 => Some(KeyCode::Digit2),",
    "        Code::Digit3 => Some(KeyCode::Digit3),",
    "        Code::Digit4 => Some(KeyCode::Digit4),",
    "        Code::Digit5 => Some(KeyCode::Digit5),",
    "        Code::Digit6 => Some(KeyCode::Digit6),",
    "        Code::Digit7 => Some(KeyCode::Digit7),",
    "        Code::Digit8 => Some(KeyCode::Digit8),",
    "        Code::Digit9 => Some(KeyCode::Digit9),",
    "        Code::F1 => Some(KeyCode::F1),",
    "        Code::F2 => Some(KeyCode::F2),",
    "        Code::F3 => Some(KeyCode::F3),",
    "        Code::F4 => Some(KeyCode::F4),",
    "        Code::F5 => Some(KeyCode::F5),",
    "        Code::F6 => Some(KeyCode::F6),",
    "        Code::F7 => Some(KeyCode::F7),",
    "        Code::F8 => Some(KeyCode::F8),",
    "        Code::F9 => Some(KeyCode::F9),",
    "        Code::F10 => Some(KeyCode::F10),",
    "        Code::F11 => Some(KeyCode::F11),",
    "        Code::F12 => Some(KeyCode::F12),",
    "        Code::Space => Some(KeyCode::Space),",
    "        Code::Enter => Some(KeyCode::Enter),",
    "        Code::Escape => Some(KeyCode::Escape),",
    "        Code::Tab => Some(KeyCode::Tab),",
    "        Code::Backspace => Some(KeyCode::Backspace),",
    "        Code::Delete => Some(KeyCode::Delete),",
    "        Code::Home => Some(KeyCode::Home),",
    "        Code::End => Some(KeyCode::End),",
    "        Code::PageUp => Some(KeyCode::PageUp),",
    "        Code::PageDown => Some(KeyCode::PageDown),",
    "        Code::ArrowUp => Some(KeyCode::ArrowUp),",
    "        Code::ArrowDown => Some(KeyCode::ArrowDown),",
    "        Code::ArrowLeft => Some(KeyCode::ArrowLeft),",
    "        Code::ArrowRight => Some(KeyCode::ArrowRight),",
    "        Code::Slash => Some(KeyCode::Slash),",
    "        Code::Comma => Some(KeyCode::Comma),",
    "        Code::Period => Some(KeyCode::Period),",
    "        Code::Minus => Some(KeyCode::Minus),",
    "        Code::Equal => Some(KeyCode::Equal),",
    "        Code::BracketLeft => Some(KeyCode::BracketLeft),",
    "        Code::BracketRight => Some(KeyCode::BracketRight),",
    "        Code::Backslash => Some(KeyCode::Backslash),",
    "        Code::Semicolon => Some(KeyCode::Semicolon),",
    "        Code::Quote => Some(KeyCode::Quote),",
    "        Code::Backquote => Some(KeyCode::Backquote),",
    "        _ => None,",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_iced_key_to_code(",
    "    key: &iced::keyboard::Key,",
    "    physical: iced::keyboard::key::Physical,",
    "    modifiers: draki_runtime::shortcut::ShortcutModifiers,",
    ") -> Option<draki_runtime::shortcut::KeyCode> {",
    "    use draki_runtime::shortcut::{KeyCode, ShortcutModifiers};",
    "    match key {",
    "        iced::keyboard::Key::Named(named) => {",
    "            use iced::keyboard::key::Named;",
    "            match named {",
    "                Named::Space => Some(KeyCode::Space),",
    "                Named::Enter => Some(KeyCode::Enter),",
    "                Named::Escape => Some(KeyCode::Escape),",
    "                Named::Tab => Some(KeyCode::Tab),",
    "                Named::Backspace => Some(KeyCode::Backspace),",
    "                Named::Delete => Some(KeyCode::Delete),",
    "                Named::Home => Some(KeyCode::Home),",
    "                Named::End => Some(KeyCode::End),",
    "                Named::PageUp => Some(KeyCode::PageUp),",
    "                Named::PageDown => Some(KeyCode::PageDown),",
    "                Named::ArrowUp => Some(KeyCode::ArrowUp),",
    "                Named::ArrowDown => Some(KeyCode::ArrowDown),",
    "                Named::ArrowLeft => Some(KeyCode::ArrowLeft),",
    "                Named::ArrowRight => Some(KeyCode::ArrowRight),",
    "                Named::F1 => Some(KeyCode::F1),",
    "                Named::F2 => Some(KeyCode::F2),",
    "                Named::F3 => Some(KeyCode::F3),",
    "                Named::F4 => Some(KeyCode::F4),",
    "                Named::F5 => Some(KeyCode::F5),",
    "                Named::F6 => Some(KeyCode::F6),",
    "                Named::F7 => Some(KeyCode::F7),",
    "                Named::F8 => Some(KeyCode::F8),",
    "                Named::F9 => Some(KeyCode::F9),",
    "                Named::F10 => Some(KeyCode::F10),",
    "                Named::F11 => Some(KeyCode::F11),",
    "                Named::F12 => Some(KeyCode::F12),",
    "                _ => None,",
    "            }",
    "        }",
    "        iced::keyboard::Key::Character(ch) => {",
    "            let s = ch.as_str();",
    "            if let Some(code) = KeyCode::parse_token(s) {",
    "                Some(code)",
    "            } else if modifiers.contains(ShortcutModifiers::SHIFT)",
    "                && let Some(code) = KeyCode::from_shifted_symbol(s)",
    "            {",
    "                Some(code)",
    "            } else {",
    "                __draki_iced_physical_to_code(physical)",
    "            }",
    "        }",
    "        iced::keyboard::Key::Unidentified => __draki_iced_physical_to_code(physical),",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_iced_key_event(",
    "    event: &iced::Event,",
    "    status: iced::event::Status,",
    ") -> Option<draki_runtime::shortcut::ShortcutKeyEvent> {",
    "    use draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutKeyEvent, ShortcutModifiers};",
    "    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {",
    "        key,",
    "        physical_key,",
    "        modifiers,",
    "        repeat,",
    "        ..",
    "    }) = event",
    "    else {",
    "        return None;",
    "    };",
    "    let mods = __draki_iced_modifiers(*modifiers);",
    "    let code = __draki_iced_key_to_code(key, *physical_key, mods)?;",
    "    let shortcut = Shortcut::new(mods, code);",
    "    let is_builtin_nav =",
    "        shortcut == Shortcut::new(ShortcutModifiers::ALT, KeyCode::ArrowLeft)",
    "            || shortcut == Shortcut::new(ShortcutModifiers::ALT, KeyCode::ArrowRight);",
    "    if !is_builtin_nav",
    "        && !DRAKI_DECLARED_SHORTCUTS",
    "            .iter()",
    "            .any(|binding| binding.matches_key(shortcut))",
    "    {",
    "        return None;",
    "    }",
    "    Some(ShortcutKeyEvent::new(",
    "        shortcut,",
    "        *repeat,",
    "        status == iced::event::Status::Captured,",
    "    ))",
    "}",
  ];
}
