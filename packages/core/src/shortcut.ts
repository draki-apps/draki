import type { ContractActionFn } from "./contract.ts";
import type { BoolInput } from "./ops.ts";
import { extractBinding } from "./proxy.ts";
import {
  DRAKI_BINDING_SYMBOL,
  StaticEvalError,
  type CombinedActionBinding,
  type ContractActionBinding,
  type IrShortcutDecl,
  type IrValue,
  type LocalActionBinding,
  type ParsedShortcutSpec,
  type RouteActionBinding,
  type RouterActionBinding,
  type ShortcutActionIrValue,
  type ShortcutKeyCode,
  type ThemeActionBinding,
} from "./types.ts";

export type ShortcutAction =
  | LocalActionBinding
  | ContractActionBinding
  | CombinedActionBinding
  | ThemeActionBinding
  | RouterActionBinding
  | RouteActionBinding
  | ContractActionFn<[]>;

export interface ShortcutOptions {
  /** Reactive boolean condition; shortcut only triggers when true. */
  when?: BoolInput;
  /** Allow shortcut to fire while an `<Input>` or `<TextEditor>` has focus (default: false). */
  allowInInput?: boolean;
  /** Allow repeated triggers while the key is held down (default: false). */
  repeat?: boolean;
  /** Optional human-readable description for documentation, XML IR, and DevTools. */
  description?: string;
}

const KEY_TOKEN_MAP: Readonly<Record<string, ShortcutKeyCode>> = {
  A: "KeyA", KEYA: "KeyA",
  B: "KeyB", KEYB: "KeyB",
  C: "KeyC", KEYC: "KeyC",
  D: "KeyD", KEYD: "KeyD",
  E: "KeyE", KEYE: "KeyE",
  F: "KeyF", KEYF: "KeyF",
  G: "KeyG", KEYG: "KeyG",
  H: "KeyH", KEYH: "KeyH",
  I: "KeyI", KEYI: "KeyI",
  J: "KeyJ", KEYJ: "KeyJ",
  K: "KeyK", KEYK: "KeyK",
  L: "KeyL", KEYL: "KeyL",
  M: "KeyM", KEYM: "KeyM",
  N: "KeyN", KEYN: "KeyN",
  O: "KeyO", KEYO: "KeyO",
  P: "KeyP", KEYP: "KeyP",
  Q: "KeyQ", KEYQ: "KeyQ",
  R: "KeyR", KEYR: "KeyR",
  S: "KeyS", KEYS: "KeyS",
  T: "KeyT", KEYT: "KeyT",
  U: "KeyU", KEYU: "KeyU",
  V: "KeyV", KEYV: "KeyV",
  W: "KeyW", KEYW: "KeyW",
  X: "KeyX", KEYX: "KeyX",
  Y: "KeyY", KEYY: "KeyY",
  Z: "KeyZ", KEYZ: "KeyZ",
  "0": "Digit0", DIGIT0: "Digit0",
  "1": "Digit1", DIGIT1: "Digit1",
  "2": "Digit2", DIGIT2: "Digit2",
  "3": "Digit3", DIGIT3: "Digit3",
  "4": "Digit4", DIGIT4: "Digit4",
  "5": "Digit5", DIGIT5: "Digit5",
  "6": "Digit6", DIGIT6: "Digit6",
  "7": "Digit7", DIGIT7: "Digit7",
  "8": "Digit8", DIGIT8: "Digit8",
  "9": "Digit9", DIGIT9: "Digit9",
  F1: "F1",
  F2: "F2",
  F3: "F3",
  F4: "F4",
  F5: "F5",
  F6: "F6",
  F7: "F7",
  F8: "F8",
  F9: "F9",
  F10: "F10",
  F11: "F11",
  F12: "F12",
  SPACE: "Space",
  ENTER: "Enter", RETURN: "Enter",
  ESCAPE: "Escape", ESC: "Escape",
  TAB: "Tab",
  BACKSPACE: "Backspace",
  DELETE: "Delete", DEL: "Delete",
  HOME: "Home",
  END: "End",
  PAGEUP: "PageUp", PGUP: "PageUp",
  PAGEDOWN: "PageDown", PGDN: "PageDown",
  ARROWUP: "ArrowUp", UP: "ArrowUp",
  ARROWDOWN: "ArrowDown", DOWN: "ArrowDown",
  ARROWLEFT: "ArrowLeft", LEFT: "ArrowLeft",
  ARROWRIGHT: "ArrowRight", RIGHT: "ArrowRight",
  "/": "Slash", SLASH: "Slash",
  ",": "Comma", COMMA: "Comma",
  ".": "Period", PERIOD: "Period",
  "-": "Minus", MINUS: "Minus",
  "=": "Equal", EQUAL: "Equal", PLUS: "Equal",
  "[": "BracketLeft", BRACKETLEFT: "BracketLeft",
  "]": "BracketRight", BRACKETRIGHT: "BracketRight",
  "\\": "Backslash", BACKSLASH: "Backslash",
  ";": "Semicolon", SEMICOLON: "Semicolon",
  "'": "Quote", QUOTE: "Quote",
  "`": "Backquote", BACKQUOTE: "Backquote", GRAVE: "Backquote",
};

type ModifierKind = "ctrl" | "shift" | "alt" | "meta" | "cmd_or_ctrl";

const MODIFIER_TOKEN_MAP: Readonly<Record<string, ModifierKind>> = {
  CMD: "meta",
  COMMAND: "meta",
  SUPER: "meta",
  META: "meta",
  CTRL: "ctrl",
  CONTROL: "ctrl",
  ALT: "alt",
  OPTION: "alt",
  SHIFT: "shift",
  CMDORCTRL: "cmd_or_ctrl",
  COMMANDORCONTROL: "cmd_or_ctrl",
  CMDORCONTROL: "cmd_or_ctrl",
  COMMANDORCTRL: "cmd_or_ctrl",
  MOD: "cmd_or_ctrl",
};

/**
 * Parses and validates a declarative shortcut string (e.g. `"CmdOrCtrl+Shift+K"`, `"Escape"`, `"Alt+/"`)
 * into a platform-portable [`ParsedShortcutSpec`].
 */
export function parseShortcutString(input: string): ParsedShortcutSpec {
  if (typeof input !== "string" || input.trim().length === 0) {
    throw new StaticEvalError(`useShortcut() requires a non-empty shortcut string (e.g. "CmdOrCtrl+K").`);
  }

  let ctrl = false;
  let shift = false;
  let alt = false;
  let meta = false;
  let cmdOrCtrl = false;
  let key: ShortcutKeyCode | undefined;

  const trimmed = input.trim();
  for (const rawToken of trimmed.split("+")) {
    const token = rawToken.trim();
    if (token.length === 0) {
      throw new StaticEvalError(
        `Invalid shortcut "${input}": contains an empty token between "+" separators.`,
      );
    }
    const upper = token.toUpperCase();
    const mod = MODIFIER_TOKEN_MAP[upper];
    if (mod) {
      if (key !== undefined) {
        throw new StaticEvalError(
          `Invalid shortcut "${input}": modifier "${token}" must appear before the main key.`,
        );
      }
      if (
        (mod === "ctrl" && (ctrl || cmdOrCtrl)) ||
        (mod === "meta" && (meta || cmdOrCtrl)) ||
        (mod === "cmd_or_ctrl" && (cmdOrCtrl || ctrl || meta)) ||
        (mod === "shift" && shift) ||
        (mod === "alt" && alt)
      ) {
        throw new StaticEvalError(`Invalid shortcut "${input}": duplicate or conflicting modifier "${token}".`);
      }
      if (mod === "ctrl") ctrl = true;
      else if (mod === "shift") shift = true;
      else if (mod === "alt") alt = true;
      else if (mod === "meta") meta = true;
      else cmdOrCtrl = true;
      continue;
    }

    const parsedKey = KEY_TOKEN_MAP[upper];
    if (parsedKey) {
      if (key !== undefined) {
        throw new StaticEvalError(
          `Invalid shortcut "${input}": multiple main keys specified ("${token}").`,
        );
      }
      key = parsedKey;
      continue;
    }

    throw new StaticEvalError(
      `Invalid shortcut "${input}": unrecognized modifier or key "${token}".`,
    );
  }

  if (key === undefined) {
    throw new StaticEvalError(
      `Invalid shortcut "${input}": shortcut must include a non-modifier main key.`,
    );
  }

  return {
    raw: trimmed,
    ctrl,
    shift,
    alt,
    meta,
    cmd_or_ctrl: cmdOrCtrl,
    key,
  };
}

export function formatCanonicalShortcut(spec: ParsedShortcutSpec): string {
  const parts: string[] = [];
  if (spec.cmd_or_ctrl) parts.push("CmdOrCtrl");
  if (spec.meta) parts.push("Meta");
  if (spec.ctrl) parts.push("Ctrl");
  if (spec.alt) parts.push("Alt");
  if (spec.shift) parts.push("Shift");
  parts.push(spec.key);
  return parts.join("+");
}

function makeRouteAction(binding: RouteActionBinding): RouteActionBinding {
  return Object.freeze({
    [DRAKI_BINDING_SYMBOL]: binding,
    ...binding,
  }) as unknown as RouteActionBinding;
}

/**
 * Declarative route navigation action usable in `useShortcut(...)`, `<Button onClick={...}>`, etc.
 */
export function navigate(
  href: string,
  options?: { replace?: boolean },
): RouteActionBinding {
  if (typeof href !== "string" || !href.startsWith("/")) {
    throw new StaticEvalError(
      `navigate(href) requires a static route string starting with "/".`,
    );
  }
  return makeRouteAction({
    kind: "route_action",
    action: options?.replace ? "replace" : "push",
    href,
  });
}

export function lowerShortcutAction(
  action: unknown,
  keysLabel: string,
): ShortcutActionIrValue {
  const binding = extractBinding(action);
  if (!binding) {
    throw new StaticEvalError(
      `useShortcut("${keysLabel}", action) requires a declarative action (useUiState action, contract action, batch(...), theme.*, route.push/goBack/goForward, or navigate(...)).`,
    );
  }
  if (binding.kind === "contract_action") {
    if (binding.acceptsPayload && (!binding.args || binding.args.length === 0)) {
      throw new StaticEvalError(
        `useShortcut("${keysLabel}") received payload-taking contract action "${binding.variant}" without arguments. Call it with arguments (e.g. actions.${binding.variant}(...)).`,
      );
    }
    return binding;
  }
  if (
    binding.kind === "local_action" ||
    binding.kind === "combined_action" ||
    binding.kind === "theme_action" ||
    binding.kind === "router_action" ||
    binding.kind === "route_action"
  ) {
    return binding;
  }
  throw new StaticEvalError(
    `useShortcut("${keysLabel}") does not support "${binding.kind}" bindings. Pass a unit action instead of a payload setter.`,
  );
}

export function lowerShortcutWhen(
  when: BoolInput | undefined,
  keysLabel: string,
): { skip: boolean; value?: IrValue } {
  if (when === undefined || when === true) {
    return { skip: false };
  }
  if (when === false) {
    return { skip: true };
  }
  const binding = extractBinding(when);
  if (binding?.kind === "state") {
    if (binding.path.length === 0) {
      throw new StaticEvalError(
        `useShortcut("${keysLabel}", ..., { when }) cannot bind root state directly; pass a boolean field or expression.`,
      );
    }
    return {
      skip: false,
      value: {
        kind: "state",
        path: binding.path,
        ...(binding.source ? { source: binding.source } : {}),
      },
    };
  }
  if (binding?.kind === "expr") {
    return { skip: false, value: { kind: "expr", expr: binding.expr } };
  }
  if (
    binding?.kind === "route_is" ||
    binding?.kind === "route_starts_with" ||
    binding?.kind === "route_query_has" ||
    binding?.kind === "route_can_go_back" ||
    binding?.kind === "route_can_go_forward" ||
    binding?.kind === "route_is_loading" ||
    binding?.kind === "route_has_error" ||
    binding?.kind === "theme_is_dark" ||
    binding?.kind === "theme_is_light" ||
    binding?.kind === "theme_is_system"
  ) {
    return { skip: false, value: binding };
  }
  throw new StaticEvalError(
    `useShortcut("${keysLabel}", ..., { when }) expects a boolean literal or symbolic boolean expression.`,
  );
}

export function buildShortcutDecls(
  keys: string | readonly string[],
  action: ShortcutAction,
  options?: ShortcutOptions,
): IrShortcutDecl[] {
  const keyList = Array.isArray(keys) ? keys : [keys];
  if (keyList.length === 0) {
    throw new StaticEvalError(`useShortcut() requires at least one shortcut key combination.`);
  }
  if (options?.allowInInput !== undefined && typeof options.allowInInput !== "boolean") {
    throw new StaticEvalError(`useShortcut() option "allowInInput" must be a static boolean.`);
  }
  if (options?.repeat !== undefined && typeof options.repeat !== "boolean") {
    throw new StaticEvalError(`useShortcut() option "repeat" must be a static boolean.`);
  }
  if (options?.description !== undefined && typeof options.description !== "string") {
    throw new StaticEvalError(`useShortcut() option "description" must be a static string.`);
  }

  const label = keyList.join(", ");
  const loweredAction = lowerShortcutAction(action, label);
  const loweredWhen = lowerShortcutWhen(options?.when, label);
  const parsedSpecs = keyList.map((k) => parseShortcutString(k));
  if (loweredWhen.skip) {
    return [];
  }

  return parsedSpecs.map((spec) => ({
    keys: spec,
    action: loweredAction,
    ...(loweredWhen.value ? { when: loweredWhen.value } : {}),
    ...(options?.allowInInput ? { allow_in_input: true } : {}),
    ...(options?.repeat ? { repeat: true } : {}),
    ...(options?.description ? { description: options.description } : {}),
  }));
}
