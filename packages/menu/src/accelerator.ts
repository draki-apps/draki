import { StaticEvalError } from "@draki/core";

export type AcceleratorPlatform = "macos" | "linux" | "windows" | "wasm";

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

type ModifierSlot = "meta" | "ctrl" | "alt" | "shift" | "cmd_or_ctrl";

function parseModifierToken(
  upper: string,
  platform?: AcceleratorPlatform,
): ModifierSlot | null {
  switch (upper) {
    case "CMD":
    case "COMMAND":
    case "SUPER":
    case "META":
      return "meta";
    case "CTRL":
    case "CONTROL":
      return "ctrl";
    case "ALT":
    case "OPTION":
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

/**
 * Validates a cross-platform menu accelerator string (for example `"CmdOrCtrl+S"` or `"Alt+F4"`).
 * Throws {@link StaticEvalError} on empty input, empty tokens, duplicate modifiers, invalid ordering,
 * or unrecognized keys.
 */
export function validateAccelerator(
  input: string,
  platform?: AcceleratorPlatform,
): string {
  if (typeof input !== "string" || input.trim().length === 0) {
    throw new StaticEvalError("Menu accelerator string must not be empty.");
  }

  const trimmed = input.trim();
  const seenModifiers = new Set<ModifierSlot>();
  let mainKey: string | null = null;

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
      if (mainKey !== null) {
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
      if (mainKey !== null) {
        throw new StaticEvalError(
          `Invalid menu accelerator "${input}": multiple main keys specified ("${token}").`,
        );
      }
      mainKey = token;
      continue;
    }

    throw new StaticEvalError(
      `Invalid menu accelerator "${input}": unrecognized modifier or key "${token}".`,
    );
  }

  if (mainKey === null) {
    throw new StaticEvalError(
      `Invalid menu accelerator "${input}": accelerator must include a non-modifier main key.`,
    );
  }

  return trimmed;
}
