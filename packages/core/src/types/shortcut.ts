import type {
  CombinedActionBinding,
  ContractActionBinding,
  IrValue,
  LocalActionBinding,
  RouteActionBinding,
  RouterActionBinding,
  ThemeActionBinding,
} from "./ir.ts";

/** Canonical key code variants matching `draki_runtime::shortcut::KeyCode` 1-to-1. */
export type ShortcutKeyCode =
  | "KeyA"
  | "KeyB"
  | "KeyC"
  | "KeyD"
  | "KeyE"
  | "KeyF"
  | "KeyG"
  | "KeyH"
  | "KeyI"
  | "KeyJ"
  | "KeyK"
  | "KeyL"
  | "KeyM"
  | "KeyN"
  | "KeyO"
  | "KeyP"
  | "KeyQ"
  | "KeyR"
  | "KeyS"
  | "KeyT"
  | "KeyU"
  | "KeyV"
  | "KeyW"
  | "KeyX"
  | "KeyY"
  | "KeyZ"
  | "Digit0"
  | "Digit1"
  | "Digit2"
  | "Digit3"
  | "Digit4"
  | "Digit5"
  | "Digit6"
  | "Digit7"
  | "Digit8"
  | "Digit9"
  | "F1"
  | "F2"
  | "F3"
  | "F4"
  | "F5"
  | "F6"
  | "F7"
  | "F8"
  | "F9"
  | "F10"
  | "F11"
  | "F12"
  | "Space"
  | "Enter"
  | "Escape"
  | "Tab"
  | "Backspace"
  | "Delete"
  | "Home"
  | "End"
  | "PageUp"
  | "PageDown"
  | "ArrowUp"
  | "ArrowDown"
  | "ArrowLeft"
  | "ArrowRight"
  | "Slash"
  | "Comma"
  | "Period"
  | "Minus"
  | "Equal"
  | "BracketLeft"
  | "BracketRight"
  | "Backslash"
  | "Semicolon"
  | "Quote"
  | "Backquote";

/** Platform-portable parsed keyboard shortcut specification stored in IR. */
export interface ParsedShortcutSpec {
  raw: string;
  ctrl: boolean;
  shift: boolean;
  alt: boolean;
  meta: boolean;
  cmd_or_ctrl: boolean;
  key: ShortcutKeyCode;
}

export type ShortcutActionIrValue =
  | LocalActionBinding
  | ContractActionBinding
  | CombinedActionBinding
  | ThemeActionBinding
  | RouterActionBinding
  | RouteActionBinding;

/** Declarative in-app shortcut declaration attached to a page, layout, or slot IR document. */
export interface IrShortcutDecl {
  keys: ParsedShortcutSpec;
  action: ShortcutActionIrValue;
  when?: IrValue;
  allow_in_input?: boolean;
  repeat?: boolean;
  description?: string;
}
