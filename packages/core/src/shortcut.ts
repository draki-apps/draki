import { getActiveLocalStateCollector } from "./context.ts";
import type { ContractActionFn } from "./contract.ts";
import { DRAKI_EXPR_KIND_SYMBOL, type BoolInput } from "./ops.ts";
import { extractBinding } from "./proxy.ts";
import { validateStaticRouteHref } from "./router/url.ts";
import {
  DRAKI_BINDING_SYMBOL,
  StaticEvalError,
  type CombinedActionBinding,
  type ContractActionBinding,
  type IrExpr,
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

const SHORTCUT_PARSE_CACHE = new Map<string, ParsedShortcutSpec>();
const SHORTCUT_CACHE_MAX = 512;

/**
 * Parses and validates a declarative shortcut string (e.g. `"CmdOrCtrl+Shift+K"`, `"Escape"`, `"Alt+/"`)
 * into a platform-portable [`ParsedShortcutSpec`].
 */
export function parseShortcutString(input: string): ParsedShortcutSpec {
  if (typeof input !== "string" || input.trim().length === 0) {
    throw new StaticEvalError(`useShortcut() requires a non-empty shortcut string (e.g. "CmdOrCtrl+K").`);
  }

  const trimmed = input.trim();
  const cached = SHORTCUT_PARSE_CACHE.get(trimmed);
  if (cached !== undefined) return cached;

  let ctrl = false;
  let shift = false;
  let alt = false;
  let meta = false;
  let cmdOrCtrl = false;
  let key: ShortcutKeyCode | undefined;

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

  const spec: ParsedShortcutSpec = Object.freeze({
    raw: trimmed,
    ctrl,
    shift,
    alt,
    meta,
    cmd_or_ctrl: cmdOrCtrl,
    key,
  });
  if (SHORTCUT_PARSE_CACHE.size >= SHORTCUT_CACHE_MAX) SHORTCUT_PARSE_CACHE.clear();
  SHORTCUT_PARSE_CACHE.set(trimmed, spec);
  return spec;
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
  validateStaticRouteHref(
    href,
    `navigate(href) requires a static route string starting with "/".`,
    "navigate(href)",
  );
  return makeRouteAction({
    kind: "route_action",
    action: options?.replace ? "replace" : "push",
    href,
  });
}

const EMPTY_BOUND_VARS: ReadonlySet<string> = new Set();

function getExprKind(value: unknown): unknown {
  if ((typeof value !== "object" && typeof value !== "function") || value === null) {
    return undefined;
  }
  return (value as Record<symbol, unknown>)[DRAKI_EXPR_KIND_SYMBOL];
}

function shortcutScope(keysLabel: string, part: "action" | "when"): string {
  return `useShortcut("${keysLabel}") ${part}`;
}

export function assertNoLoopScopedIrExpr(
  expr: IrExpr,
  context: string,
  boundVars: ReadonlySet<string> = EMPTY_BOUND_VARS,
): void {
  switch (expr.kind) {
    case "state":
      if (expr.index_var !== undefined || expr.key_expr !== undefined) {
        const scopeDesc =
          expr.index_var !== undefined ? `index "${expr.index_var}"` : "keyed loop scope";
        throw new StaticEvalError(
          `${context} cannot reference loop-scoped state "${expr.path.join(".")}" (${scopeDesc}) because it is registered outside <For> loops.`,
        );
      }
      return;
    case "loop_item":
      throw new StaticEvalError(
        `${context} cannot reference loop-scoped item "${expr.var_name}" because it is registered outside <For> loops.`,
      );
    case "loop_index":
      throw new StaticEvalError(
        `${context} cannot reference loop-scoped index "${expr.var_name}" because it is registered outside <For> loops.`,
      );
    case "op_var":
      if (!boundVars.has(expr.name)) {
        throw new StaticEvalError(
          `${context} cannot reference unbound lambda variable "${expr.name}" outside its enclosing expression.`,
        );
      }
      return;
    case "op_call":
    case "method_call":
      for (const arg of expr.args) {
        assertNoLoopScopedIrExpr(arg, context, boundVars);
      }
      return;
    case "op_lambda": {
      const nextBound = new Set(boundVars);
      for (const param of expr.params) {
        nextBound.add(param);
      }
      assertNoLoopScopedIrExpr(expr.body, context, nextBound);
      return;
    }
    case "literal_struct":
      for (const fieldExpr of Object.values(expr.fields)) {
        assertNoLoopScopedIrExpr(fieldExpr, context, boundVars);
      }
      return;
    case "literal_struct_list":
      for (const itemFields of expr.items) {
        for (const fieldExpr of Object.values(itemFields)) {
          assertNoLoopScopedIrExpr(fieldExpr, context, boundVars);
        }
      }
      return;
    default:
      return;
  }
}

function validateShortcutAction(action: ShortcutActionIrValue, keysLabel: string): void {
  if (action.kind === "contract_action") {
    if (action.acceptsPayload && (!action.args || action.args.length === 0)) {
      throw new StaticEvalError(
        `useShortcut("${keysLabel}") received payload-taking contract action "${action.variant}" without arguments. Call it with arguments (e.g. actions.${action.variant}(...)).`,
      );
    }
    for (const arg of action.args ?? []) {
      assertNoLoopScopedIrExpr(arg, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
    }
    return;
  }
  if (action.kind === "local_action") {
    for (const op of action.ops) {
      if (
        op.op === "remove_at" &&
        (op.index_var !== undefined ||
          op.scope_index_var !== undefined ||
          op.key_expr !== undefined)
      ) {
        const badScope =
          op.index_var ?? op.scope_index_var ?? "keyed loop scope";
        throw new StaticEvalError(
          `useShortcut("${keysLabel}") action cannot use loop-scoped index "${badScope}" in removeAt() because shortcuts are registered at page/layout scope outside <For> loops.`,
        );
      }
      if (op.op === "remove_at" && op.index_expr !== undefined) {
        assertNoLoopScopedIrExpr(op.index_expr, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
      }
      if ("index_var" in op && op.index_var !== undefined) {
        throw new StaticEvalError(
          `useShortcut("${keysLabel}") action cannot use loop-scoped state "${op.field}" (index "${op.index_var}") because shortcuts are registered at page/layout scope outside <For> loops.`,
        );
      }
      if ("key_expr" in op && op.key_expr !== undefined) {
        throw new StaticEvalError(
          `useShortcut("${keysLabel}") action cannot use loop-scoped state "${op.field}" (keyed loop scope) because shortcuts are registered at page/layout scope outside <For> loops.`,
        );
      }
      if (
        op.op === "push_from" &&
        (op.source_index_var !== undefined || op.source_key_expr !== undefined)
      ) {
        const scopeDesc =
          op.source_index_var !== undefined
            ? `index "${op.source_index_var}"`
            : "keyed loop scope";
        throw new StaticEvalError(
          `useShortcut("${keysLabel}") action cannot use loop-scoped state "${op.source_field}" (${scopeDesc}) because shortcuts are registered at page/layout scope outside <For> loops.`,
        );
      }
      if (op.op === "set_expr") {
        assertNoLoopScopedIrExpr(op.expr, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
      }
      if (op.op === "set_struct_field") {
        assertNoLoopScopedIrExpr(op.value, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
      }
      if (op.op === "set_struct") {
        assertNoLoopScopedIrExpr(op.value, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
      }
      if (op.op === "push_struct") {
        for (const valExpr of Object.values(op.fields)) {
          assertNoLoopScopedIrExpr(valExpr, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
        }
      }
      if (op.op === "update_struct_at") {
        assertNoLoopScopedIrExpr(op.index, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
        for (const valExpr of Object.values(op.fields)) {
          assertNoLoopScopedIrExpr(valExpr, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
        }
        if (op.nested_fields) {
          for (const nested of op.nested_fields) {
            assertNoLoopScopedIrExpr(nested.value, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
          }
        }
      }
      if (op.op === "toggle_struct_at") {
        assertNoLoopScopedIrExpr(op.index, shortcutScope(keysLabel, "action"), EMPTY_BOUND_VARS);
      }
    }
    return;
  }
  if (action.kind === "combined_action") {
    for (const sub of action.actions) {
      validateShortcutAction(sub, keysLabel);
    }
  }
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
  if (
    binding.kind === "contract_action" ||
    binding.kind === "local_action" ||
    binding.kind === "combined_action" ||
    binding.kind === "theme_action" ||
    binding.kind === "router_action" ||
    binding.kind === "route_action"
  ) {
    validateShortcutAction(binding, keysLabel);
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
  if (!binding) {
    throw new StaticEvalError(
      `useShortcut("${keysLabel}", ..., { when }) expects a boolean literal or symbolic boolean expression.`,
    );
  }
  if (binding.kind === "loop_item" || binding.kind === "loop_index") {
    throw new StaticEvalError(
      `useShortcut("${keysLabel}", ..., { when }) cannot reference loop-scoped "${binding.kind}" ("${binding.varName}") because shortcuts are registered at page/layout scope outside <For> loops.`,
    );
  }

  const exprKind = getExprKind(when);
  if (exprKind !== undefined && exprKind !== "bool") {
    throw new StaticEvalError(
      `useShortcut("${keysLabel}", ..., { when }) requires a boolean expression, received "${String(exprKind)}" expression.`,
    );
  }

  if (binding.kind === "state") {
    if (binding.index_var !== undefined || binding.key_expr !== undefined) {
      const scopeDesc =
        binding.index_var !== undefined ? `index "${binding.index_var}"` : "keyed loop scope";
      throw new StaticEvalError(
        `useShortcut("${keysLabel}", ..., { when }) cannot reference loop-scoped state "${binding.path.join(".")}" (${scopeDesc}) because shortcuts are registered at page/layout scope outside <For> loops.`,
      );
    }
    if (binding.path.length === 0) {
      throw new StaticEvalError(
        `useShortcut("${keysLabel}", ..., { when }) cannot bind root state directly; pass a boolean field or expression.`,
      );
    }
    const collector = getActiveLocalStateCollector();
    if (collector && binding.source !== "data") {
      const decl = collector.decls.find((d) => d.id === binding.path[0]);
      if (decl) {
        if (decl.kind === "struct") {
          if (binding.path.length < 2) {
            throw new StaticEvalError(
              `useShortcut("${keysLabel}", ..., { when }) requires a boolean field on struct state "${decl.id}".`,
            );
          }
          let curFields = decl.fields;
          let resolvedField = undefined;
          for (let i = 1; i < binding.path.length; i++) {
            const seg = binding.path[i]!;
            const found = curFields.find((f) => f.rust_name === seg);
            if (!found) {
              resolvedField = undefined;
              break;
            }
            if (i < binding.path.length - 1) {
              if (found.kind !== "struct" || !found.struct_fields) {
                throw new StaticEvalError(
                  `useShortcut("${keysLabel}", ..., { when }) cannot access nested path "${binding.path.join(".")}" through non-struct field "${found.name}".`,
                );
              }
              curFields = found.struct_fields;
            } else {
              resolvedField = found;
            }
          }
          if (resolvedField && resolvedField.kind !== "bool") {
            throw new StaticEvalError(
              `useShortcut("${keysLabel}", ..., { when }) requires a boolean field, but "${binding.path.join(".")}" has non-boolean kind "${resolvedField.kind}".`,
            );
          }
        } else {
          if (decl.kind !== "bool") {
            throw new StaticEvalError(
              `useShortcut("${keysLabel}", ..., { when }) requires a boolean state, but "${decl.id}" has non-boolean kind "${decl.kind}".`,
            );
          }
          if (binding.path.length !== 1) {
            throw new StaticEvalError(
              `useShortcut("${keysLabel}", ..., { when }) cannot access nested path "${binding.path.join(".")}" on boolean local state "${decl.id}".`,
            );
          }
        }
      }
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
  if (binding.kind === "expr") {
    if (exprKind !== "bool") {
      throw new StaticEvalError(
        `useShortcut("${keysLabel}", ..., { when }) requires a boolean expression, received untyped expression.`,
      );
    }
    if (binding.expr.kind === "literal_bool") {
      return binding.expr.value ? { skip: false } : { skip: true };
    }
    assertNoLoopScopedIrExpr(binding.expr, shortcutScope(keysLabel, "when"), EMPTY_BOUND_VARS);
    return { skip: false, value: { kind: "expr", expr: binding.expr } };
  }
  if (
    binding.kind === "route_is" ||
    binding.kind === "route_starts_with" ||
    binding.kind === "route_query_has" ||
    binding.kind === "route_can_go_back" ||
    binding.kind === "route_can_go_forward" ||
    binding.kind === "route_is_loading" ||
    binding.kind === "route_has_error" ||
    binding.kind === "theme_is_dark" ||
    binding.kind === "theme_is_light" ||
    binding.kind === "theme_is_system"
  ) {
    return { skip: false, value: binding };
  }
  throw new StaticEvalError(
    `useShortcut("${keysLabel}", ..., { when }) expects a boolean literal or symbolic boolean expression.`,
  );
}

/**
 * Rejects duplicate shortcut registrations within the same page/layout/slot unit when a later
 * registration unconditionally shadows an earlier unconditional binding (or shares the exact
 * same canonical key, `{ when }` condition, and `allowInInput` scope). Distinct `{ when }`
 * guards remain valid for LIFO overlay/modal shortcut stacking.
 */
export function assertNoShortcutCollision(
  existingDecls: readonly IrShortcutDecl[],
  newDecl: IrShortcutDecl,
  hookLabel = "useShortcut",
): void {
  const newCanonical = formatCanonicalShortcut(newDecl.keys);
  const newAllowInInput = Boolean(newDecl.allow_in_input);

  for (const prev of existingDecls) {
    if (formatCanonicalShortcut(prev.keys) !== newCanonical) continue;
    const prevAllowInInput = Boolean(prev.allow_in_input);

    if (prev.when === undefined && newDecl.when === undefined) {
      if (prevAllowInInput === newAllowInInput || newAllowInInput) {
        throw new StaticEvalError(
          `Duplicate unconditional shortcut "${newDecl.keys.raw}" in ${hookLabel}(): collides with earlier "${prev.keys.raw}" (canonical "${newCanonical}") and would unconditionally shadow it. Combine actions via batch(...) or add distinct { when } conditions.`,
        );
      }
      continue;
    }

    if (
      prev.when !== undefined &&
      newDecl.when !== undefined &&
      prevAllowInInput === newAllowInInput &&
      JSON.stringify(prev.when) === JSON.stringify(newDecl.when)
    ) {
      throw new StaticEvalError(
        `Duplicate conditional shortcut "${newDecl.keys.raw}" in ${hookLabel}(): collides with earlier "${prev.keys.raw}" (canonical "${newCanonical}") under the exact same { when } condition. Combine actions via batch(...) or use distinct { when } conditions.`,
      );
    }
  }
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

  if (parsedSpecs.length > 1) {
    const seenInCall = new Map<string, string>();
    for (const spec of parsedSpecs) {
      const canonical = formatCanonicalShortcut(spec);
      const prevRaw = seenInCall.get(canonical);
      if (prevRaw !== undefined) {
        throw new StaticEvalError(
          `Duplicate shortcut "${spec.raw}" in useShortcut(): collides with "${prevRaw}" (both canonicalize to "${canonical}").`,
        );
      }
      seenInCall.set(canonical, spec.raw);
    }
  }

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
