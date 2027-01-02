/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Button,
  Container,
  Show,
  StaticEvalError,
  Text,
  batch,
  focus,
  useId,
  type BatchableAction,
  type BoolInput,
  type ButtonProps,
  type ContainerProps,
  type DrakiChild,
  type DrakiElement,
  type NumInput,
  type ShortcutAction,
  type StrInput,
} from "@draki/core";
import { a11y, normalizeTargetA11yId, type AnnouncementPoliteness } from "./effects.ts";
import { combineActiveGuard, registerOptionalShortcut } from "./keyboard.ts";
import { a11yProps } from "./props.ts";

export type LandmarkRole =
  | "main"
  | "navigation"
  | "banner"
  | "complementary"
  | "contentinfo"
  | "region";

export type LiveRegionRole = "status" | "alert" | "log" | "timer" | "marquee";

export type LiveRegionRelevant =
  | "additions"
  | "removals"
  | "text"
  | "all"
  | "additions text";

const VALID_LANDMARK_ROLES = new Set<string>([
  "main",
  "navigation",
  "banner",
  "complementary",
  "contentinfo",
  "region",
]);

const VALID_FOCUS_TRAP_ROLES = new Set<string>(["dialog", "alertdialog", "group"]);

const VALID_LIVE_REGION_ROLES = new Set<string>([
  "status",
  "alert",
  "log",
  "timer",
  "marquee",
]);

const VALID_LIVE_RELEVANT_VALUES = new Set<string>([
  "additions",
  "removals",
  "text",
  "all",
  "additions text",
]);

type ExtraA11yHtmlAttrs = {
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
};

function assertComponentBoolean(
  value: unknown,
  tag: string,
  prop: string,
): void {
  if (value !== undefined && typeof value !== "boolean") {
    throw new StaticEvalError(
      `<${tag} ${prop}={...}> must be a boolean.`,
      { tag, prop },
    );
  }
}

function extractSafeA11yAttrs(
  rest: Record<string, unknown>,
  componentTag: string,
): Record<string, BoolInput | StrInput | NumInput> {
  const safe: Record<string, BoolInput | StrInput | NumInput> = {};
  for (const [key, value] of Object.entries(rest)) {
    if (value === undefined) continue;
    if (key.startsWith("data-") || key.startsWith("aria-")) {
      safe[key] = value as BoolInput | StrInput | NumInput;
      continue;
    }
    throw new StaticEvalError(
      `Unsupported prop "${key}" on <${componentTag}>. Only documented props, data-*, and aria-* attributes are allowed.`,
      { tag: componentTag, prop: key },
    );
  }
  return safe;
}

function resolveOptionalTrapId(): string {
  try {
    return useId("focus_trap");
  } catch (err) {
    if (
      err instanceof StaticEvalError &&
      err.message.includes("compile-time component evaluation")
    ) {
      return "focus_trap";
    }
    throw err;
  }
}

export interface LandmarkProps extends ExtraA11yHtmlAttrs {
  as: LandmarkRole;
  /** Optional static landmark ID lowered to `data-a11y-id` (and defaulting `tabIndex` to `-1` for `<SkipLink>` targeting). */
  id?: string;
  /** Programmatic/tab focus index lowered safely to `data-a11y-tabindex` (defaults to `-1` when `id` is set). */
  tabIndex?: number;
  label?: StrInput;
  description?: StrInput;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  hoverStyle?: ContainerProps["hoverStyle"];
  darkStyle?: ContainerProps["darkStyle"];
  children?: DrakiChild;
}

export function Landmark({
  as,
  id,
  tabIndex,
  label,
  description,
  class: classAttr,
  className,
  style,
  hoverStyle,
  darkStyle,
  children,
  ...rest
}: LandmarkProps): DrakiElement {
  if (!VALID_LANDMARK_ROLES.has(as)) {
    throw new StaticEvalError(
      `<Landmark as="${String(as)}"> must be one of: main, navigation, banner, complementary, contentinfo, region.`,
      { tag: "Landmark", prop: "as" },
    );
  }
  const cleanId =
    id !== undefined
      ? normalizeTargetA11yId(id, '<Landmark id="...">', "Landmark", "id", false)
      : undefined;
  const extraAttrs = extractSafeA11yAttrs(rest, "Landmark");
  const resolvedTabIndex =
    tabIndex !== undefined ? tabIndex : cleanId !== undefined ? -1 : undefined;
  const attrs = a11yProps({
    role: as,
    label,
    description,
    ...(resolvedTabIndex !== undefined ? { tabIndex: resolvedTabIndex } : {}),
  });

  return (
    <Container
      {...extraAttrs}
      {...attrs}
      {...(cleanId !== undefined ? { "data-a11y-id": cleanId } : {})}
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(style !== undefined ? { style } : {})}
      {...(hoverStyle !== undefined ? { hoverStyle } : {})}
      {...(darkStyle !== undefined ? { darkStyle } : {})}
    >
      {children}
    </Container>
  );
}

export type FocusTrapRole = "dialog" | "alertdialog" | "group";

export interface FocusTrapProps extends ExtraA11yHtmlAttrs {
  /** Optional static trap ID; auto-generated via `useId("focus_trap")` when omitted. */
  id?: string;
  active?: BoolInput;
  /** Static or reactive disabled flag suspending trap shortcuts while keeping the container mounted. */
  disabled?: BoolInput;
  label?: StrInput;
  description?: StrInput;
  modal?: boolean;
  role?: FocusTrapRole;
  /** Optional Escape key action declaratively registered via `useShortcut("Escape", ...)` while active. */
  onEscape?: ShortcutAction;
  /** Whether `Escape` fires while an `<Input>` or `<TextEditor>` inside the trap is focused (default: `true`). */
  escapeAllowInInput?: boolean;
  /** When true, binds `Tab` and `Shift+Tab` to `a11y.cycleFocusNext()` / `a11y.cycleFocusPrevious()` while active. */
  trapTab?: boolean;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  hoverStyle?: ContainerProps["hoverStyle"];
  darkStyle?: ContainerProps["darkStyle"];
  children?: DrakiChild;
}

export function FocusTrap({
  id,
  active,
  disabled,
  label,
  description,
  modal,
  role,
  onEscape,
  escapeAllowInInput = true,
  trapTab,
  class: classAttr,
  className,
  style,
  hoverStyle,
  darkStyle,
  children,
  ...rest
}: FocusTrapProps): DrakiElement {
  const cleanId =
    id === undefined
      ? resolveOptionalTrapId()
      : normalizeTargetA11yId(id, '<FocusTrap id="...">', "FocusTrap", "id", false);

  assertComponentBoolean(modal, "FocusTrap", "modal");
  assertComponentBoolean(trapTab, "FocusTrap", "trapTab");
  assertComponentBoolean(escapeAllowInInput, "FocusTrap", "escapeAllowInInput");

  if (role !== undefined && !VALID_FOCUS_TRAP_ROLES.has(role)) {
    throw new StaticEvalError(
      `<FocusTrap role="${String(role)}"> must be "dialog", "alertdialog", or "group".`,
      { tag: "FocusTrap", prop: "role" },
    );
  }

  const extraAttrs = extractSafeA11yAttrs(rest, "FocusTrap");
  const resolvedRole: FocusTrapRole = role ?? (modal ? "dialog" : "group");
  const shortcutGuard: BoolInput = combineActiveGuard(active ?? true, disabled);

  if (onEscape !== undefined) {
    registerOptionalShortcut("Escape", onEscape, {
      when: shortcutGuard,
      allowInInput: escapeAllowInInput,
      description: `Dismiss focus trap "${cleanId}"`,
    });
  }
  if (trapTab) {
    registerOptionalShortcut("Tab", a11y.cycleFocusNext(), {
      when: shortcutGuard,
      allowInInput: true,
      repeat: true,
      description: `Advance focus in trap "${cleanId}"`,
    });
    registerOptionalShortcut("Shift+Tab", a11y.cycleFocusPrevious(), {
      when: shortcutGuard,
      allowInInput: true,
      repeat: true,
      description: `Reverse focus in trap "${cleanId}"`,
    });
  }

  const attrs = a11yProps({
    role: resolvedRole,
    ...(modal !== undefined ? { modal } : {}),
    ...(disabled !== undefined ? { disabled } : {}),
    ...(label !== undefined ? { label } : {}),
    ...(description !== undefined ? { description } : {}),
  });

  const container = (
    <Container
      {...extraAttrs}
      {...attrs}
      data-a11y-focus-trap={cleanId}
      data-a11y-trap-active={
        active === undefined ? "true" : typeof active === "boolean" ? String(active) : active
      }
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(style !== undefined ? { style } : {})}
      {...(hoverStyle !== undefined ? { hoverStyle } : {})}
      {...(darkStyle !== undefined ? { darkStyle } : {})}
    >
      {children}
    </Container>
  );

  if (active !== undefined) {
    return <Show when={active}>{container}</Show>;
  }
  return container;
}

export interface LiveRegionProps extends ExtraA11yHtmlAttrs {
  id?: string;
  politeness?: AnnouncementPoliteness;
  role?: LiveRegionRole;
  atomic?: boolean;
  busy?: BoolInput;
  relevant?: LiveRegionRelevant;
  label?: StrInput;
  description?: StrInput;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  hoverStyle?: ContainerProps["hoverStyle"];
  darkStyle?: ContainerProps["darkStyle"];
  children?: DrakiChild;
}

export function LiveRegion({
  id,
  politeness = "polite",
  role,
  atomic = true,
  busy,
  relevant,
  label,
  description,
  class: classAttr,
  className,
  style,
  hoverStyle,
  darkStyle,
  children,
  ...rest
}: LiveRegionProps): DrakiElement {
  if (politeness !== "polite" && politeness !== "assertive") {
    throw new StaticEvalError(
      `<LiveRegion politeness="${String(politeness)}"> must be "polite" or "assertive".`,
      { tag: "LiveRegion", prop: "politeness" },
    );
  }
  if (role !== undefined && !VALID_LIVE_REGION_ROLES.has(role)) {
    throw new StaticEvalError(
      `<LiveRegion role="${String(role)}"> must be "status", "alert", "log", "timer", or "marquee".`,
      { tag: "LiveRegion", prop: "role" },
    );
  }
  assertComponentBoolean(atomic, "LiveRegion", "atomic");
  if (
    relevant !== undefined &&
    (typeof relevant !== "string" || !VALID_LIVE_RELEVANT_VALUES.has(relevant))
  ) {
    throw new StaticEvalError(
      `<LiveRegion relevant="${String(relevant)}"> must be "additions", "removals", "text", "all", or "additions text".`,
      { tag: "LiveRegion", prop: "relevant" },
    );
  }

  const cleanId =
    id !== undefined
      ? normalizeTargetA11yId(id, '<LiveRegion id="...">', "LiveRegion", "id", false)
      : undefined;
  const extraAttrs = extractSafeA11yAttrs(rest, "LiveRegion");
  const resolvedRole = role ?? (politeness === "assertive" ? "alert" : "status");
  const attrs = a11yProps({
    role: resolvedRole,
    live: politeness,
    ...(busy !== undefined ? { busy } : {}),
    label,
    description,
  });
  return (
    <Container
      {...extraAttrs}
      {...attrs}
      {...(cleanId !== undefined ? { "data-a11y-id": cleanId } : {})}
      data-a11y-atomic={String(atomic)}
      {...(relevant !== undefined ? { "data-a11y-relevant": relevant } : {})}
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(style !== undefined ? { style } : {})}
      {...(hoverStyle !== undefined ? { hoverStyle } : {})}
      {...(darkStyle !== undefined ? { darkStyle } : {})}
    >
      {children}
    </Container>
  );
}

export interface VisuallyHiddenProps extends ExtraA11yHtmlAttrs {
  id?: string;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  hoverStyle?: ContainerProps["hoverStyle"];
  darkStyle?: ContainerProps["darkStyle"];
  children?: DrakiChild;
}

/**
 * Clips content to a 1x1 logical pixel container while keeping it exposed to screen readers.
 */
export function VisuallyHidden({
  id,
  class: classAttr,
  className,
  style,
  hoverStyle,
  darkStyle,
  children,
  ...rest
}: VisuallyHiddenProps): DrakiElement {
  const cleanId =
    id !== undefined
      ? normalizeTargetA11yId(id, '<VisuallyHidden id="...">', "VisuallyHidden", "id", false)
      : undefined;
  const extraAttrs = extractSafeA11yAttrs(rest, "VisuallyHidden");
  const mergedStyle: NonNullable<ContainerProps["style"]> = {
    width: 1,
    height: 1,
    overflow: "hidden",
    ...style,
  };
  return (
    <Container
      {...extraAttrs}
      {...(cleanId !== undefined ? { "data-a11y-id": cleanId } : {})}
      data-a11y-visually-hidden="true"
      style={mergedStyle}
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(hoverStyle !== undefined ? { hoverStyle } : {})}
      {...(darkStyle !== undefined ? { darkStyle } : {})}
    >
      {children}
    </Container>
  );
}

export interface SkipLinkProps extends ExtraA11yHtmlAttrs {
  /** Target widget or `<Landmark id="...">` identifier (accepts `"main-content"` or `"#main-content"`). */
  targetId: string;
  label?: string;
  id?: string;
  /**
   * When `true` (default), batches native widget `focus(targetId)` with `a11y.focusNode(targetId)`.
   * Set to `false` when targeting a non-widget `<Landmark id="...">` container only.
   */
  focusWidget?: boolean;
  /** Optional extra declarative action batched after focusing the skip target. */
  onActivate?: BatchableAction;
  class?: string;
  className?: string;
  style?: ButtonProps["style"];
  hoverStyle?: ButtonProps["hoverStyle"];
  darkStyle?: ButtonProps["darkStyle"];
}

export function SkipLink({
  targetId,
  label = "Skip to main content",
  id,
  focusWidget = true,
  onActivate,
  class: classAttr,
  className,
  style,
  hoverStyle,
  darkStyle,
  ...rest
}: SkipLinkProps): DrakiElement {
  const cleanTarget = normalizeTargetA11yId(
    targetId,
    '<SkipLink targetId="...">',
    "SkipLink",
    "targetId",
    true,
  );
  assertComponentBoolean(focusWidget, "SkipLink", "focusWidget");
  if (typeof label !== "string" || label.trim().length === 0) {
    throw new StaticEvalError(`<SkipLink label="..."> requires a non-empty label.`, {
      tag: "SkipLink",
      prop: "label",
    });
  }
  const cleanId =
    id !== undefined
      ? normalizeTargetA11yId(id, '<SkipLink id="...">', "SkipLink", "id", false)
      : undefined;
  const extraAttrs = extractSafeA11yAttrs(rest, "SkipLink");
  const cleanLabel = label.trim();
  const attrs = a11yProps({ role: "link", label: cleanLabel });

  const baseFocusAction = focusWidget
    ? batch(focus(cleanTarget), a11y.focusNode(cleanTarget))
    : a11y.focusNode(cleanTarget);
  const resolvedOnClick = onActivate ? batch(baseFocusAction, onActivate) : baseFocusAction;

  return (
    <Button
      {...extraAttrs}
      {...attrs}
      {...(cleanId !== undefined ? { "data-a11y-id": cleanId } : {})}
      data-a11y-skip-target={cleanTarget}
      onClick={resolvedOnClick}
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(style !== undefined ? { style } : {})}
      {...(hoverStyle !== undefined ? { hoverStyle } : {})}
      {...(darkStyle !== undefined ? { darkStyle } : {})}
    >
      <Text>{cleanLabel}</Text>
    </Button>
  );
}
