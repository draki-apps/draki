import { StaticEvalError } from "@draki/core";

export type AcceleratorPlatform = "macos" | "linux" | "windows" | "wasm";

export type AcceleratorModifier = "meta" | "ctrl" | "alt" | "shift" | "cmd_or_ctrl";

export interface ParsedAccelerator {
  readonly modifiers: readonly AcceleratorModifier[];
  readonly key: string;
}

const VALID_PLATFORMS: ReadonlySet<AcceleratorPlatform> = new Set([
  "macos",
  "linux",
  "windows",
  "wasm",
]);

const VALID_KEYS: ReadonlySet<string> = new Set([
  "A", "KEYA", "B", "KEYB", "C", "KEYC", "D", "KEYD", "E", "KEYE",
  "F", "KEYF", "G", "KEYG", "H", "KEYH", "I", "KEYI", "J", "KEYJ",
  "K", "KEYK", "L", "KEYL", "M", "KEYM", "N", "KEYN", "O", "KEYO",
  "P", "KEYP", "Q", "KEYQ", "R", "KEYR", "S", "KEYS", "T", "KEYT",
  "U", "KEYU", "V", "KEYV", "W", "KEYW", "X", "KEYX", "Y", "KEYY",
  "Z", "KEYZ",
  "0", "DIGIT0", "1", "DIGIT1", "2", "DIGIT2", "3", "DIGIT3", "4", "DIGIT4",
  "5", "DIGIT5", "6", "DIGIT6", "7", "DIGIT7", "8", "DIGIT8", "9", "DIGIT9",
  "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
  "SPACE", "ENTER", "RETURN", "ESCAPE", "ESC", "TAB", "BACKSPACE",
  "DELETE", "DEL", "INSERT", "INS", "HOME", "END", "PAGEUP", "PAGEDOWN",
  "ARROWUP", "UP", "ARROWDOWN", "DOWN", "ARROWLEFT", "LEFT", "ARROWRIGHT", "RIGHT",
  "MINUS", "-", "EQUAL", "=", "COMMA", ",", "PERIOD", ".", "SLASH", "/",
  "BACKSLASH", "\\", "BRACKETLEFT", "[", "BRACKETRIGHT", "]",
  "SEMICOLON", ";", "QUOTE", "'", "BACKQUOTE", "`",
]);

function assertValidPlatform(platform: AcceleratorPlatform | undefined): void {
  if (platform !== undefined && !VALID_PLATFORMS.has(platform)) {
    throw new StaticEvalError(
      `Unsupported accelerator platform "${String(platform)}". Expected "macos", "linux", "windows", or "wasm".`,
    );
  }
}

function parseModifierToken(
  upper: string,
  platform?: AcceleratorPlatform,
): AcceleratorModifier | null {
  switch (upper) {
    case "CMD":
    case "COMMAND":
    case "SUPER":
    case "WIN":
    case "META":
      return "meta";
    case "CTRL":
    case "CONTROL":
      return "ctrl";
    case "ALT":
    case "OPTION":
    case "OPT":
      return "alt";
    case "SHIFT":
      return "shift";
    case "CMDORCTRL":
    case "COMMANDORCONTROL":
    case "CMDORCONTROL":
    case "COMMANDORCTRL":
      if (platform === "macos") return "meta";
      if (platform !== undefined) return "ctrl";
      return "cmd_or_ctrl";
    default:
      return null;
  }
}

function canonicalizeMainKey(upper: string): string {
  if (upper.length === 4 && upper.startsWith("KEY")) {
    return upper.slice(3);
  }
  if (upper.length === 6 && upper.startsWith("DIGIT")) {
    return upper.slice(5);
  }
  switch (upper) {
    case "RETURN":
    case "ENTER":
      return "Enter";
    case "ESC":
    case "ESCAPE":
      return "Esc";
    case "TAB":
      return "Tab";
    case "SPACE":
      return "Space";
    case "BACKSPACE":
      return "Backspace";
    case "DEL":
    case "DELETE":
      return "Delete";
    case "INS":
    case "INSERT":
      return "Insert";
    case "HOME":
      return "Home";
    case "END":
      return "End";
    case "PAGEUP":
      return "PageUp";
    case "PAGEDOWN":
      return "PageDown";
    case "ARROWUP":
    case "UP":
      return "Up";
    case "ARROWDOWN":
    case "DOWN":
      return "Down";
    case "ARROWLEFT":
    case "LEFT":
      return "Left";
    case "ARROWRIGHT":
    case "RIGHT":
      return "Right";
    case "MINUS":
    case "-":
      return "-";
    case "EQUAL":
    case "=":
      return "=";
    case "COMMA":
    case ",":
      return ",";
    case "PERIOD":
    case ".":
      return ".";
    case "SLASH":
    case "/":
      return "/";
    case "BACKSLASH":
    case "\\":
      return "\\";
    case "BRACKETLEFT":
    case "[":
      return "[";
    case "BRACKETRIGHT":
    case "]":
      return "]";
    case "SEMICOLON":
    case ";":
      return ";";
    case "QUOTE":
    case "'":
      return "'";
    case "BACKQUOTE":
    case "`":
      return "`";
    default:
      return upper;
  }
}

const MACOS_KEY_SYMBOLS: Readonly<Record<string, string>> = {
  Enter: "↩",
  Esc: "⎋",
  Tab: "⇥",
  Backspace: "⌫",
  Delete: "⌦",
  Up: "↑",
  Down: "↓",
  Left: "←",
  Right: "→",
  PageUp: "⇞",
  PageDown: "⇟",
  Home: "↖",
  End: "↘",
};

/**
 * Parses and validates a cross-platform menu accelerator string into canonical
 * modifier slots and a normalized key token.
 */
export function parseAccelerator(
  input: string,
  platform?: AcceleratorPlatform,
): ParsedAccelerator {
  assertValidPlatform(platform);
  if (typeof input !== "string" || input.trim().length === 0) {
    throw new StaticEvalError("Menu accelerator string must not be empty.");
  }

  const trimmed = input.trim();
  const seenModifiers = new Set<AcceleratorModifier>();
  let mainKeyUpper: string | null = null;

  for (const rawToken of trimmed.split("+")) {
    const token = rawToken.trim();
    if (token.length === 0) {
      throw new StaticEvalError(
        `Invalid menu accelerator "${input}": contains an empty token between "+" separators.`,
      );
    }

    const upper = token.toUpperCase();
    const modifier = parseModifierToken(upper, platform);
    if (modifier !== null) {
      if (mainKeyUpper !== null) {
        throw new StaticEvalError(
          `Invalid menu accelerator "${input}": modifier "${token}" must appear before the main key.`,
        );
      }
      if (
        seenModifiers.has(modifier) ||
        (modifier === "cmd_or_ctrl" && (seenModifiers.has("meta") || seenModifiers.has("ctrl"))) ||
        ((modifier === "meta" || modifier === "ctrl") && seenModifiers.has("cmd_or_ctrl"))
      ) {
        throw new StaticEvalError(
          `Invalid menu accelerator "${input}": duplicate modifier "${token}".`,
        );
      }
      seenModifiers.add(modifier);
      continue;
    }

    if (VALID_KEYS.has(upper)) {
      if (mainKeyUpper !== null) {
        throw new StaticEvalError(
          `Invalid menu accelerator "${input}": multiple main keys specified ("${token}").`,
        );
      }
      mainKeyUpper = upper;
      continue;
    }

    throw new StaticEvalError(
      `Invalid menu accelerator "${input}": unrecognized modifier or key "${token}".`,
    );
  }

  if (mainKeyUpper === null) {
    throw new StaticEvalError(
      `Invalid menu accelerator "${input}": accelerator must include a non-modifier main key.`,
    );
  }

  const modifierOrder: readonly AcceleratorModifier[] =
    platform === "macos"
      ? ["ctrl", "alt", "shift", "meta"]
      : ["cmd_or_ctrl", "meta", "ctrl", "alt", "shift"];
  const orderedModifiers = modifierOrder.filter((slot) => seenModifiers.has(slot));

  return Object.freeze({
    modifiers: Object.freeze(orderedModifiers),
    key: canonicalizeMainKey(mainKeyUpper),
  });
}

/**
 * Validates a cross-platform menu accelerator string (for example `"CmdOrCtrl+S"` or `"Alt+F4"`).
 * Throws {@link StaticEvalError} on empty input, empty tokens, duplicate modifiers, invalid ordering,
 * or unrecognized keys.
 */
export function validateAccelerator(
  input: string,
  platform?: AcceleratorPlatform,
): string {
  parseAccelerator(input, platform);
  return input.trim();
}

/**
 * Formats a validated menu accelerator into a human-readable shortcut label for the target OS:
 * - `"macos"`: Apple HIG symbols in `⌃⌥⇧⌘` order (e.g. `"CmdOrCtrl+S"` -> `"⌘S"`, `"Ctrl+Shift+P"` -> `"⌃⇧P"`).
 * - `"windows"`: `"Win"`, `"Ctrl"`, `"Alt"`, `"Shift"` joined with `"+"` (e.g. `"Meta+K"` -> `"Win+K"`).
 * - `"linux"`: `"Super"`, `"Ctrl"`, `"Alt"`, `"Shift"` joined with `"+"` (e.g. `"Meta+K"` -> `"Super+K"`).
 * - `"wasm"`: `"Meta"`, `"Ctrl"`, `"Alt"`, `"Shift"` joined with `"+"`.
 * - `undefined`: Platform-neutral canonical tokens preserving `"CmdOrCtrl"` (e.g. `"CmdOrCtrl+S"`).
 */
export function formatAccelerator(
  input: string,
  platform?: AcceleratorPlatform,
): string {
  const parsed = parseAccelerator(input, platform);

  if (platform === "macos") {
    const modGlyphs = parsed.modifiers
      .map((slot) => {
        switch (slot) {
          case "ctrl":
            return "⌃";
          case "alt":
            return "⌥";
          case "shift":
            return "⇧";
          case "meta":
          case "cmd_or_ctrl":
            return "⌘";
        }
      })
      .join("");
    const keyGlyph = MACOS_KEY_SYMBOLS[parsed.key] ?? parsed.key;
    return `${modGlyphs}${keyGlyph}`;
  }

  const metaLabel =
    platform === "windows" ? "Win" : platform === "linux" ? "Super" : "Meta";
  const parts: string[] = parsed.modifiers.map((slot) => {
    switch (slot) {
      case "cmd_or_ctrl":
        return "CmdOrCtrl";
      case "meta":
        return metaLabel;
      case "ctrl":
        return "Ctrl";
      case "alt":
        return "Alt";
      case "shift":
        return "Shift";
    }
  });
  parts.push(parsed.key);
  return parts.join("+");
}
