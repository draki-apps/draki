import type { ContractActionFn } from "../contract.ts";
import type { BoolInput, NumInput, StrInput } from "../ops.ts";
import { extractBinding } from "../proxy.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type CombinedActionBinding,
  type CombinedActionItem,
  type ContractActionBinding,
  type LocalActionBinding,
  type RouteActionBinding,
  type RouterActionBinding,
  type ThemeActionBinding,
} from "../types.ts";
import { lowerEffectArg, makeAction, type StringSetter } from "./types.ts";

export type EffectArgInput = StrInput | NumInput | BoolInput;

/**
 * Built-in native OS clipboard effects (compiled directly to `iced::clipboard` / GPUI clipboard).
 */
export const clipboard = {
  write(value: StrInput): LocalActionBinding {
    return makeAction([
      {
        op: "clipboard_write",
        value: lowerEffectArg(value, "clipboard.write(value)"),
      },
    ]);
  },
  read(setter: StringSetter): LocalActionBinding {
    const binding = extractBinding(setter);
    if (binding?.kind === "local_setter" && binding.valueKind === "string") {
      return makeAction([
        {
          op: "clipboard_read",
          target_field: binding.field,
          ...(binding.index_var ? { target_index_var: binding.index_var } : {}),
          ...(binding.key_expr ? { target_key_expr: binding.key_expr } : {}),
        },
      ]);
    }
    throw new StaticEvalError(
      `clipboard.read(setter) requires a string useUiState("") setter.`,
    );
  },
};

/**
 * Extensible declarative plugin effect primitive for ANY built-in or third-party Draki plugin.
 * Compiles to a host `draki_runtime::PluginEvent` dispatch with optional string result binding.
 */
export function pluginEffect(
  plugin: string,
  command: string,
  args: readonly EffectArgInput[] = [],
  targetSetter?: StringSetter,
): LocalActionBinding {
  const cleanPlugin = typeof plugin === "string" ? plugin.trim() : "";
  if (!cleanPlugin || !/^[a-zA-Z0-9_-]+$/.test(cleanPlugin)) {
    throw new StaticEvalError(
      `pluginEffect(plugin, command) requires a non-empty alphanumeric/hyphen/underscore plugin identifier.`,
    );
  }
  const cleanCommand = typeof command === "string" ? command.trim() : "";
  if (!cleanCommand || !/^[a-zA-Z0-9_.:-]+$/.test(cleanCommand)) {
    throw new StaticEvalError(
      `pluginEffect("${cleanPlugin}", command) requires a non-empty command name.`,
    );
  }
  const loweredArgs = args.map((arg) =>
    lowerEffectArg(arg, `pluginEffect("${cleanPlugin}", "${cleanCommand}")`),
  );

  let targetField: string | undefined;
  let targetIndexVar: string | undefined;
  let targetKeyExpr: LocalActionBinding["ops"][number] extends never ? never : import("../types.ts").IrExpr | undefined;
  if (targetSetter !== undefined) {
    const binding = extractBinding(targetSetter);
    if (binding?.kind === "local_setter" && binding.valueKind === "string") {
      targetField = binding.field;
      targetIndexVar = binding.index_var;
      targetKeyExpr = binding.key_expr;
    } else {
      throw new StaticEvalError(
        `pluginEffect("${cleanPlugin}", "${cleanCommand}") targetSetter requires a string useUiState("") setter.`,
      );
    }
  }

  return makeAction([
    {
      op: "plugin_effect",
      plugin: cleanPlugin,
      command: cleanCommand,
      args: loweredArgs,
      ...(targetField !== undefined ? { target_field: targetField } : {}),
      ...(targetIndexVar !== undefined ? { target_index_var: targetIndexVar } : {}),
      ...(targetKeyExpr !== undefined ? { target_key_expr: targetKeyExpr } : {}),
    },
  ]);
}

/**
 * Declarative OS URL/file opener effects (`draki-plugin-opener`).
 */
export const opener = {
  openUrl(url: StrInput): LocalActionBinding {
    return pluginEffect("opener", "open_url", [url]);
  },
  openPath(path: StrInput): LocalActionBinding {
    return pluginEffect("opener", "open_path", [path]);
  },
  revealPath(path: StrInput): LocalActionBinding {
    return pluginEffect("opener", "reveal_path", [path]);
  },
};

/**
 * Declarative native desktop notification effect (`draki-plugin-notification`).
 */
export function notify(title: StrInput, body?: StrInput): LocalActionBinding {
  const args: EffectArgInput[] = body !== undefined ? [title, body] : [title];
  return pluginEffect("notification", "send", args);
}

export interface DialogFileOptions {
  title?: StrInput;
  directory?: StrInput;
  fileName?: StrInput;
}

export type DialogMessageLevel = "info" | "warning" | "error";
export type DialogMessageButtons = "ok" | "okCancel" | "yesNo" | "yesNoCancel";

export interface DialogMessageOptions {
  title: StrInput;
  description?: StrInput;
  level?: DialogMessageLevel | StrInput;
  buttons?: DialogMessageButtons | StrInput;
}

export interface DialogMessageBodyOptions {
  description?: StrInput;
  level?: DialogMessageLevel | StrInput;
  buttons?: DialogMessageButtons | StrInput;
}

function isPlainOptionsRecord(val: unknown): val is Record<string, unknown> {
  return (
    typeof val === "object" &&
    val !== null &&
    !Array.isArray(val) &&
    extractBinding(val) === null
  );
}

function buildFileDialogArgs(opts?: DialogFileOptions): EffectArgInput[] {
  if (!opts) return [];
  if (opts.fileName !== undefined) {
    return [opts.title ?? "", opts.directory ?? "", opts.fileName];
  }
  if (opts.directory !== undefined) {
    return [opts.title ?? "", opts.directory];
  }
  if (opts.title !== undefined) {
    return [opts.title];
  }
  return [];
}

function buildMessageDialogArgs(
  title: StrInput,
  opts?: DialogMessageBodyOptions,
): EffectArgInput[] {
  if (!opts) return [title];
  if (opts.buttons !== undefined) {
    return [title, opts.description ?? "", opts.level ?? "info", opts.buttons];
  }
  if (opts.level !== undefined) {
    return [title, opts.description ?? "", opts.level];
  }
  if (opts.description !== undefined) {
    return [title, opts.description];
  }
  return [title];
}

function messageImpl(
  first: StrInput | DialogMessageOptions,
  second?: StrInput | DialogMessageBodyOptions | StringSetter,
  third?: StringSetter,
): LocalActionBinding {
  if (isPlainOptionsRecord(first)) {
    const opts = first as unknown as DialogMessageOptions;
    if (opts.title === undefined) {
      throw new StaticEvalError(`dialog.message(options) requires a "title" property.`);
    }
    return pluginEffect(
      "dialog",
      "message",
      buildMessageDialogArgs(opts.title, opts),
      second as StringSetter | undefined,
    );
  }
  const title = first as StrInput;
  if (second === undefined) {
    return pluginEffect("dialog", "message", [title]);
  }
  if (isPlainOptionsRecord(second)) {
    return pluginEffect(
      "dialog",
      "message",
      buildMessageDialogArgs(title, second as DialogMessageBodyOptions),
      third,
    );
  }
  if (third !== undefined) {
    return pluginEffect("dialog", "message", [title, second as StrInput], third);
  }
  const secondBinding = extractBinding(second);
  if (secondBinding?.kind === "local_setter") {
    return pluginEffect("dialog", "message", [title], second as StringSetter);
  }
  if (typeof second === "string" || secondBinding !== null) {
    return pluginEffect("dialog", "message", [title, second as StrInput]);
  }
  return pluginEffect("dialog", "message", [title], second as StringSetter);
}

/**
 * Declarative native OS file & message dialog effects (`draki-plugin-dialog`).
 */
export const dialog: {
  openFile(targetSetter: StringSetter, options?: DialogFileOptions): LocalActionBinding;
  pickFiles(targetSetter: StringSetter, options?: DialogFileOptions): LocalActionBinding;
  pickFolder(targetSetter: StringSetter, options?: DialogFileOptions): LocalActionBinding;
  saveFile(targetSetter: StringSetter, options?: DialogFileOptions): LocalActionBinding;
  message(title: StrInput, targetSetter?: StringSetter): LocalActionBinding;
  message(title: StrInput, description: StrInput, targetSetter?: StringSetter): LocalActionBinding;
  message(
    title: StrInput,
    options: DialogMessageBodyOptions,
    targetSetter?: StringSetter,
  ): LocalActionBinding;
  message(options: DialogMessageOptions, targetSetter?: StringSetter): LocalActionBinding;
} = {
  openFile(targetSetter: StringSetter, options?: DialogFileOptions): LocalActionBinding {
    return pluginEffect("dialog", "pick_file", buildFileDialogArgs(options), targetSetter);
  },
  pickFiles(targetSetter: StringSetter, options?: DialogFileOptions): LocalActionBinding {
    return pluginEffect("dialog", "pick_files", buildFileDialogArgs(options), targetSetter);
  },
  pickFolder(targetSetter: StringSetter, options?: DialogFileOptions): LocalActionBinding {
    return pluginEffect("dialog", "pick_folder", buildFileDialogArgs(options), targetSetter);
  },
  saveFile(targetSetter: StringSetter, options?: DialogFileOptions): LocalActionBinding {
    return pluginEffect("dialog", "save_file", buildFileDialogArgs(options), targetSetter);
  },
  message: messageImpl,
};

/**
 * Declarative OS keychain / secret-store effects (`draki-plugin-secret-store`).
 */
export const secretStore = {
  set(key: StrInput, value: StrInput, targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("secret-store", "set", [key, value], targetSetter);
  },
  get(key: StrInput, targetSetter: StringSetter): LocalActionBinding {
    return pluginEffect("secret-store", "get", [key], targetSetter);
  },
  has(key: StrInput, targetSetter: StringSetter): LocalActionBinding {
    return pluginEffect("secret-store", "has", [key], targetSetter);
  },
  delete(key: StrInput, targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("secret-store", "delete", [key], targetSetter);
  },
};

/**
 * Declarative login autostart effects (`draki-plugin-autostart`).
 */
export const autostart = {
  enable(targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("autostart", "enable", [], targetSetter);
  },
  disable(targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("autostart", "disable", [], targetSetter);
  },
  toggle(targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("autostart", "toggle", [], targetSetter);
  },
  query(targetSetter: StringSetter): LocalActionBinding {
    return pluginEffect("autostart", "query", [], targetSetter);
  },
};

/**
 * Declarative application updater effects (`draki-plugin-updater`).
 */
export const updater = {
  check(targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("updater", "check", [], targetSetter);
  },
  downloadAndInstall(
    updatePayloadJson?: StrInput | StringSetter,
    targetSetter?: StringSetter,
  ): LocalActionBinding {
    if (updatePayloadJson === undefined) {
      return pluginEffect("updater", "download_and_install", []);
    }
    const binding = extractBinding(updatePayloadJson);
    if (binding?.kind === "local_setter" && targetSetter === undefined) {
      return pluginEffect("updater", "download_and_install", [], updatePayloadJson as StringSetter);
    }
    return pluginEffect(
      "updater",
      "download_and_install",
      [updatePayloadJson as StrInput],
      targetSetter,
    );
  },
  checkAndInstall(targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("updater", "check_and_install", [], targetSetter);
  },
};

/**
 * Declarative screen capture effects (`draki-plugin-screenshot`).
 */
export const screenshot = {
  capturePrimary(targetSetter: StringSetter): LocalActionBinding {
    return pluginEffect("screenshot", "capture_primary", [], targetSetter);
  },
};

/** Options passed to `windows.open(...)` for opening a named secondary window. */
export interface OpenWindowOptions {
  label: StrInput;
  route?: StrInput;
  title?: StrInput;
  width?: NumInput;
  height?: NumInput;
  decorations?: BoolInput;
  resizable?: BoolInput;
  alwaysOnTop?: BoolInput;
  focusIfExists?: BoolInput;
}

/**
 * Declarative multi-window lifecycle, routing, and cross-window messaging effects
 * (`draki-plugin-multi-window`).
 */
export const windows = {
  open(options: OpenWindowOptions, targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect(
      "multi-window",
      "open",
      [
        options.label,
        options.route ?? "/",
        options.title ?? "",
        options.width ?? 960,
        options.height ?? 640,
        options.decorations ?? true,
        options.resizable ?? true,
        options.alwaysOnTop ?? false,
        options.focusIfExists ?? true,
      ],
      targetSetter,
    );
  },
  close(label: StrInput, targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("multi-window", "close", [label], targetSetter);
  },
  closeAll(targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("multi-window", "close_all", [], targetSetter);
  },
  focus(label: StrInput, targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("multi-window", "focus", [label], targetSetter);
  },
  navigate(label: StrInput, route: StrInput, targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("multi-window", "navigate", [label, route], targetSetter);
  },
  setTitle(label: StrInput, title: StrInput, targetSetter?: StringSetter): LocalActionBinding {
    return pluginEffect("multi-window", "set_title", [label, title], targetSetter);
  },
  setSize(
    label: StrInput,
    width: NumInput,
    height: NumInput,
    targetSetter?: StringSetter,
  ): LocalActionBinding {
    return pluginEffect("multi-window", "set_size", [label, width, height], targetSetter);
  },
  broadcast(topic: StrInput, payload: StrInput, from: StrInput = "main"): LocalActionBinding {
    return pluginEffect("multi-window", "broadcast", [from, topic, payload]);
  },
  send(
    to: StrInput,
    topic: StrInput,
    payload: StrInput,
    from: StrInput = "main",
  ): LocalActionBinding {
    return pluginEffect("multi-window", "send_message", [from, to, topic, payload]);
  },
  list(targetSetter: StringSetter): LocalActionBinding {
    return pluginEffect("multi-window", "list", [], targetSetter);
  },
  count(targetSetter: StringSetter): LocalActionBinding {
    return pluginEffect("multi-window", "count", [], targetSetter);
  },
};

/**
 * Built-in native Iced widget focus & scroll operations (compiled to `iced::widget::operation`).
 */
export function focus(targetId: string): LocalActionBinding {
  if (typeof targetId !== "string" || targetId.trim().length === 0) {
    throw new StaticEvalError(`focus(id) requires a non-empty static widget id string.`);
  }
  return makeAction([{ op: "widget_focus", target_id: targetId.trim() }]);
}

export function focusNext(): LocalActionBinding {
  return makeAction([{ op: "widget_focus_next" }]);
}

export function focusPrevious(): LocalActionBinding {
  return makeAction([{ op: "widget_focus_previous" }]);
}

/** Moves focus off the active input and back to the window shortcut handle. */
export function blur(): LocalActionBinding {
  return makeAction([{ op: "widget_blur" }]);
}

export function snapToEnd(targetId: string): LocalActionBinding {
  if (typeof targetId !== "string" || targetId.trim().length === 0) {
    throw new StaticEvalError(`snapToEnd(id) requires a non-empty static widget id string.`);
  }
  return makeAction([{ op: "widget_snap_to_end", target_id: targetId.trim() }]);
}

export type BatchableAction =
  | LocalActionBinding
  | ContractActionBinding
  | CombinedActionBinding
  | RouteActionBinding
  | RouterActionBinding
  | ThemeActionBinding
  | ContractActionFn<[]>
  | undefined
  | null
  | false;

/**
 * Combine multiple declarative state/contract/route/theme actions into a single atomic Rust
 * message handler. `undefined`, `null`, and `false` entries are ignored for ergonomic composition.
 * Example: `onClick={batch(actions.createFile(draft), setDraft.clear, setOpen(false), route.push("/home"))}`
 */
export function batch(...actions: readonly LocalActionBinding[]): LocalActionBinding;
export function batch(
  ...actions: readonly BatchableAction[]
): LocalActionBinding | CombinedActionBinding;
export function batch(
  ...actions: readonly BatchableAction[]
): LocalActionBinding | CombinedActionBinding {
  const flat: CombinedActionItem[] = [];
  for (const act of actions) {
    if (act === undefined || act === null || act === false) continue;
    const binding = extractBinding(act);
    if (
      binding?.kind === "local_action" ||
      binding?.kind === "contract_action" ||
      binding?.kind === "route_action" ||
      binding?.kind === "router_action" ||
      binding?.kind === "theme_action"
    ) {
      flat.push(binding);
    } else if (binding?.kind === "combined_action") {
      flat.push(...binding.actions);
    } else {
      throw new StaticEvalError(
        `batch(...) only accepts declarative state actions (useUiState), contract actions (actions.*), route/router actions, theme actions, or nested batch(...) actions.`,
      );
    }
  }
  if (flat.length === 0) {
    throw new StaticEvalError(`batch() requires at least one state or contract action.`);
  }

  const coalesced: CombinedActionItem[] = [];
  for (const item of flat) {
    if (item.kind === "local_action") {
      const prev = coalesced[coalesced.length - 1];
      if (prev?.kind === "local_action") {
        coalesced[coalesced.length - 1] = {
          kind: "local_action",
          ops: [...prev.ops, ...item.ops],
        };
      } else {
        coalesced.push({ kind: "local_action", ops: [...item.ops] });
      }
    } else {
      coalesced.push(item);
    }
  }

  if (coalesced.length === 1 && coalesced[0]!.kind === "local_action") {
    if (coalesced[0]!.ops.length === 0) {
      throw new StaticEvalError(`batch() requires at least one state action.`);
    }
    return makeAction(coalesced[0]!.ops);
  }

  const combined: CombinedActionBinding = {
    kind: "combined_action",
    actions: coalesced,
  };
  return Object.freeze({
    [DRAKI_BINDING_SYMBOL]: combined,
    ...combined,
  }) as unknown as CombinedActionBinding;
}
