import type { IrChild, IrNode, IrSourceLocation, IrValue, RgbaColor } from "@draki/core";

export const WCAG_AA_NORMAL = 4.5;
export const WCAG_AA_LARGE = 3.0;
export const WCAG_AAA_NORMAL = 7.0;
export const WCAG_AAA_LARGE = 4.5;

const DEFAULT_LIGHT_BG: RgbaColor = { r: 255, g: 255, b: 255, a: 1 };
const DEFAULT_DARK_BG: RgbaColor = { r: 9, g: 9, b: 11, a: 1 };

const INTERACTIVE_PRIMITIVE_TAGS = new Set([
  "Button",
  "Input",
  "Link",
  "Checkbox",
  "Switch",
  "Slider",
  "Select",
  "Radio",
  "ComboBox",
  "TextEditor",
]);

const INTERACTIVE_ARIA_ROLES = new Set([
  "button",
  "link",
  "checkbox",
  "switch",
  "radio",
  "textinput",
  "textbox",
  "searchbox",
  "combobox",
  "option",
  "spinbutton",
  "slider",
  "tab",
  "menuitem",
  "menuitemcheckbox",
  "menuitemradio",
  "treeitem",
]);

const TEXT_BEARING_TAGS = new Set([
  "Text",
  "Button",
  "Link",
  "Input",
  "Span",
  "RichText",
  "TextEditor",
  "Markdown",
]);

const BOLD_WEIGHTS = new Set(["bold", "extrabold", "black"]);

export type A11yAuditSeverity = "error" | "warning";

export type A11yAuditRule =
  | "missing-accessible-name"
  | "insufficient-contrast"
  | "duplicate-id"
  | "heading-level-skip"
  | "invalid-heading-level"
  | "focusable-inside-hidden"
  | "modal-missing-label"
  | "modal-missing-focusable-child";

export interface A11yAuditFinding {
  rule: A11yAuditRule;
  severity: A11yAuditSeverity;
  tag: string;
  path: string;
  theme?: "light" | "dark";
  message: string;
  contrastRatio?: number;
  requiredRatio?: number;
  source?: IrSourceLocation;
}

export interface A11yAuditOptions {
  level?: "AA" | "AAA";
  minContrast?: number;
  minLargeTextContrast?: number;
  defaultLightBg?: RgbaColor;
  defaultDarkBg?: RgbaColor;
  checkDarkMode?: boolean;
}

export interface A11yAuditReport {
  ok: boolean;
  clean: boolean;
  nodesChecked: number;
  errorCount: number;
  warningCount: number;
  findings: A11yAuditFinding[];
}

function clamp01(n: number): number {
  return Math.max(0, Math.min(1, n));
}

function clampByte(n: number): number {
  return Math.max(0, Math.min(255, Math.round(n)));
}

/** Porter-Duff source-over compositing of `fg` over `bg`. */
export function compositeOver(fg: RgbaColor, bg: RgbaColor): RgbaColor {
  const fa = clamp01(fg.a ?? 1);
  const ba = clamp01(bg.a ?? 1);
  const outA = fa + ba * (1 - fa);
  if (outA <= 1e-9) {
    return { r: 0, g: 0, b: 0, a: 0 };
  }
  const blend = (fc: number, bc: number) => clampByte((fc * fa + bc * ba * (1 - fa)) / outA);
  return {
    r: blend(fg.r, bg.r),
    g: blend(fg.g, bg.g),
    b: blend(fg.b, bg.b),
    a: outA,
  };
}

/** Computes WCAG 2.1 relative luminance in `[0, 1]` for an sRGB color. */
export function relativeLuminance(color: Pick<RgbaColor, "r" | "g" | "b">): number {
  const linearize = (byte: number): number => {
    const s = clamp01(byte / 255);
    return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return (
    0.2126 * linearize(color.r) +
    0.7152 * linearize(color.g) +
    0.0722 * linearize(color.b)
  );
}

/** Computes WCAG 2.1 contrast ratio in `[1, 21]` with alpha compositing. */
export function contrastRatio(
  fg: RgbaColor,
  bg: RgbaColor,
  canvasBg: RgbaColor = DEFAULT_LIGHT_BG,
): number {
  const bgAlpha = clamp01(bg.a ?? 1);
  const opaqueBg = bgAlpha < 1 ? compositeOver(bg, canvasBg) : bg;
  const fgAlpha = clamp01(fg.a ?? 1);
  const effectiveFg = fgAlpha < 1 ? compositeOver(fg, opaqueBg) : fg;

  const l1 = relativeLuminance(effectiveFg);
  const l2 = relativeLuminance(opaqueBg);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

interface ResolvedAuditConfig {
  minNormal: number;
  minLarge: number;
  defaultLightBg: RgbaColor;
  defaultDarkBg: RgbaColor;
  checkDarkMode: boolean;
}

interface AuditWalkState {
  config: ResolvedAuditConfig;
  findings: A11yAuditFinding[];
  nodesChecked: number;
  lastHeadingLevel?: number;
  seenIds: Set<string>;
}

interface InheritedContext {
  path: string;
  lightBg?: RgbaColor;
  darkBg?: RgbaColor;
  hasDarkAncestor: boolean;
  inHiddenSubtree: boolean;
  inVisuallyHiddenSubtree: boolean;
}

/**
 * Compile-time WCAG 2.1 accessibility auditor for lowered `@draki/core` `IrNode` trees.
 * Audits light and dark color contrast, interactive accessible names, heading hierarchy,
 * focusable descendants inside `data-a11y-hidden="true"` subtrees, and modal invariants.
 */
export function auditIrTree(
  node: IrNode,
  options: A11yAuditOptions = {},
): A11yAuditReport {
  const isAaa = options.level === "AAA";
  const config: ResolvedAuditConfig = {
    minNormal: options.minContrast ?? (isAaa ? WCAG_AAA_NORMAL : WCAG_AA_NORMAL),
    minLarge: options.minLargeTextContrast ?? (isAaa ? WCAG_AAA_LARGE : WCAG_AA_LARGE),
    defaultLightBg: options.defaultLightBg ?? DEFAULT_LIGHT_BG,
    defaultDarkBg: options.defaultDarkBg ?? DEFAULT_DARK_BG,
    checkDarkMode: options.checkDarkMode ?? true,
  };

  const state: AuditWalkState = {
    config,
    findings: [],
    nodesChecked: 0,
    seenIds: new Set(),
  };

  walkNode(node, state, {
    path: node.tag,
    hasDarkAncestor: false,
    inHiddenSubtree: false,
    inVisuallyHiddenSubtree: false,
  });

  const errorCount = state.findings.filter((f) => f.severity === "error").length;
  const warningCount = state.findings.length - errorCount;

  return {
    ok: errorCount === 0,
    clean: state.findings.length === 0,
    nodesChecked: state.nodesChecked,
    errorCount,
    warningCount,
    findings: state.findings,
  };
}

function stackBg(
  own: RgbaColor | undefined,
  parent: RgbaColor | undefined,
): RgbaColor | undefined {
  if (!own) return parent;
  if (parent && (own.a ?? 1) < 1) return compositeOver(own, parent);
  return own;
}

function walkNode(
  node: IrNode,
  state: AuditWalkState,
  inherited: InheritedContext,
): void {
  state.nodesChecked += 1;

  const ownLightBg = extractColorProp(node.props.bg);
  const ownDarkBg = extractColorProp(node.dark?.props?.bg);
  const effectiveLightBg = stackBg(ownLightBg, inherited.lightBg);
  const effectiveDarkBg = stackBg(ownDarkBg ?? ownLightBg, inherited.darkBg ?? inherited.lightBg);
  const hasDarkContext =
    inherited.hasDarkAncestor ||
    ownDarkBg !== undefined ||
    extractColorProp(node.dark?.props?.color) !== undefined;

  const isHiddenSelf = resolveA11yBool(node, "hidden") === true;
  const effectiveHidden = inherited.inHiddenSubtree || isHiddenSelf;
  const effectiveVisuallyHidden =
    inherited.inVisuallyHiddenSubtree || getDataAttrSet(node).has("a11y-visually-hidden");

  const candidateIds = new Set<string>();
  if (node.props.id?.kind === "string") {
    const trimmed = node.props.id.value.trim();
    if (trimmed.length > 0) candidateIds.add(trimmed);
  }
  const a11yIdAttr = node.attrs?.["data-a11y-id"] ?? node.props["data-a11y-id"];
  if (a11yIdAttr?.kind === "string") {
    const trimmed = a11yIdAttr.value.trim();
    if (trimmed.length > 0) candidateIds.add(trimmed);
  }
  for (const idVal of candidateIds) {
    if (state.seenIds.has(idVal)) {
      pushFinding(state, node, inherited.path, {
        rule: "duplicate-id",
        severity: "error",
        message: `Duplicate widget id "${idVal}" detected on <${node.tag}>.`,
      });
    } else {
      state.seenIds.add(idVal);
    }
  }

  const currentCtx: InheritedContext = {
    path: inherited.path,
    lightBg: effectiveLightBg,
    darkBg: effectiveDarkBg,
    hasDarkAncestor: hasDarkContext,
    inHiddenSubtree: effectiveHidden,
    inVisuallyHiddenSubtree: effectiveVisuallyHidden,
  };

  if (effectiveHidden) {
    if (isNodeFocusable(node)) {
      pushFinding(state, node, inherited.path, {
        rule: "focusable-inside-hidden",
        severity: "error",
        message: `<${node.tag}> remains focusable inside a data-a11y-hidden="true" subtree.`,
      });
    }
  } else {
    if (!effectiveVisuallyHidden) {
      auditContrast(node, state, currentCtx);
    }
    auditInteractiveName(node, state, inherited.path);
    auditHeading(node, state, inherited.path);
    auditModal(node, state, inherited.path);
  }

  const childNodes = collectNestedIrNodes(node);
  for (let i = 0; i < childNodes.length; i++) {
    const child = childNodes[i]!;
    walkNode(child, state, {
      ...currentCtx,
      path: `${inherited.path}/${child.tag}[${i}]`,
    });
  }
}

function auditContrast(
  node: IrNode,
  state: AuditWalkState,
  ctx: InheritedContext,
): void {
  const required = isLargeTextNode(node) ? state.config.minLarge : state.config.minNormal;

  const lightFg = extractColorProp(node.props.color);
  if (lightFg) {
    const bg = ctx.lightBg ?? state.config.defaultLightBg;
    const ratio = contrastRatio(lightFg, bg, state.config.defaultLightBg);
    if (ratio < required) {
      pushFinding(state, node, ctx.path, {
        rule: "insufficient-contrast",
        severity: "error",
        theme: "light",
        contrastRatio: Number(ratio.toFixed(2)),
        requiredRatio: required,
        message: `<${node.tag}> light-mode contrast ratio ${ratio.toFixed(2)}:1 is below ${required.toFixed(1)}:1.`,
      });
    }
  }

  if (state.config.checkDarkMode && ctx.hasDarkAncestor) {
    const darkFg = extractColorProp(node.dark?.props?.color) ?? lightFg;
    if (darkFg) {
      const darkBg = ctx.darkBg ?? state.config.defaultDarkBg;
      const ratio = contrastRatio(darkFg, darkBg, state.config.defaultDarkBg);
      if (ratio < required) {
        pushFinding(state, node, ctx.path, {
          rule: "insufficient-contrast",
          severity: "error",
          theme: "dark",
          contrastRatio: Number(ratio.toFixed(2)),
          requiredRatio: required,
          message: `<${node.tag}> dark-mode contrast ratio ${ratio.toFixed(2)}:1 is below ${required.toFixed(1)}:1.`,
        });
      }
    }
  }
}

function auditInteractiveName(
  node: IrNode,
  state: AuditWalkState,
  path: string,
): void {
  const role = resolveA11yRole(node);
  const isInteractive =
    INTERACTIVE_PRIMITIVE_TAGS.has(node.tag) ||
    (role !== undefined && INTERACTIVE_ARIA_ROLES.has(role));

  if (!isInteractive) return;
  if (hasAccessibleName(node)) return;

  pushFinding(state, node, path, {
    rule: "missing-accessible-name",
    severity: "error",
    message: `Interactive <${node.tag}> is missing an accessible name (provide text children, label, placeholder, or data-a11y-label).`,
  });
}

function auditHeading(
  node: IrNode,
  state: AuditWalkState,
  path: string,
): void {
  const role = resolveA11yRole(node);
  if (role !== undefined && role !== "heading") return;

  const level = resolveHeadingLevel(node);
  if (level === undefined) return;

  if (!Number.isInteger(level) || level < 1 || level > 6) {
    pushFinding(state, node, path, {
      rule: "invalid-heading-level",
      severity: "error",
      message: `<${node.tag}> specifies invalid heading level ${String(level)} (expected 1..6).`,
    });
    return;
  }

  if (state.lastHeadingLevel !== undefined && level > state.lastHeadingLevel + 1) {
    pushFinding(state, node, path, {
      rule: "heading-level-skip",
      severity: "warning",
      message: `<${node.tag}> skips heading level from H${state.lastHeadingLevel} to H${level}.`,
    });
  }
  state.lastHeadingLevel = level;
}

function auditModal(
  node: IrNode,
  state: AuditWalkState,
  path: string,
): void {
  const role = resolveA11yRole(node);
  const isModal =
    resolveA11yBool(node, "modal") === true || role === "dialog" || role === "alertdialog";
  if (!isModal) return;

  if (!hasA11yLabel(node)) {
    pushFinding(state, node, path, {
      rule: "modal-missing-label",
      severity: "error",
      message: `Modal/dialog <${node.tag}> is missing an accessible label (data-a11y-label).`,
    });
  }

  if (!hasFocusableDescendant(node)) {
    pushFinding(state, node, path, {
      rule: "modal-missing-focusable-child",
      severity: "error",
      message: `Modal/dialog <${node.tag}> has no focusable descendant.`,
    });
  }
}

function pushFinding(
  state: AuditWalkState,
  node: IrNode,
  path: string,
  detail: Omit<A11yAuditFinding, "tag" | "path" | "source">,
): void {
  state.findings.push({
    ...detail,
    tag: node.tag,
    path,
    ...(node.debug?.source ? { source: node.debug.source } : {}),
  });
}

function extractColorProp(val: IrValue | undefined): RgbaColor | undefined {
  if (!val || val.kind !== "color") return undefined;
  return { r: val.r, g: val.g, b: val.b, ...(val.a !== undefined ? { a: val.a } : {}) };
}

function isLargeTextNode(node: IrNode): boolean {
  if (!TEXT_BEARING_TAGS.has(node.tag)) return false;
  const sizeVal = node.props.size?.kind === "number" ? node.props.size.value : undefined;
  if (sizeVal === undefined) return false;
  if (sizeVal >= 24) return true;
  const weightVal = node.props.weight?.kind === "string" ? node.props.weight.value : undefined;
  return sizeVal >= 18.66 && weightVal !== undefined && BOLD_WEIGHTS.has(weightVal);
}

function getDataAttrSet(node: IrNode): ReadonlySet<string> {
  return new Set(node.debug?.dataAttrs ?? []);
}

function resolveA11yRole(node: IrNode): string | undefined {
  const prop =
    node.attrs?.["data-a11y-role"] ??
    node.props["data-a11y-role"] ??
    node.attrs?.role ??
    node.props.role;
  if (prop?.kind === "string" && prop.value.trim().length > 0) {
    return prop.value.trim().toLowerCase();
  }
  for (const attr of node.debug?.dataAttrs ?? []) {
    if (attr.startsWith("a11y-role-")) {
      return attr.slice("a11y-role-".length).toLowerCase();
    }
  }
  return undefined;
}

function resolveA11yBool(
  node: IrNode,
  attrName: "hidden" | "modal" | "disabled",
): boolean | undefined {
  const prop =
    node.attrs?.[`data-a11y-${attrName}`] ??
    node.props[`data-a11y-${attrName}`] ??
    node.attrs?.[`aria-${attrName}`] ??
    node.props[`aria-${attrName}`];
  if (prop) {
    if (prop.kind === "boolean") return prop.value;
    if (prop.kind === "string") {
      const lower = prop.value.trim().toLowerCase();
      if (lower === "true") return true;
      if (lower === "false") return false;
    }
    return undefined;
  }

  const attrs = getDataAttrSet(node);
  if (attrs.has(`a11y-${attrName}-false`) || attrs.has(`a11y-${attrName}-dynamic`)) {
    return false;
  }
  if (attrs.has(`a11y-${attrName}`)) {
    return true;
  }
  return undefined;
}

function resolveHeadingLevel(node: IrNode): number | undefined {
  const prop =
    node.attrs?.["data-a11y-level"] ??
    node.props["data-a11y-level"] ??
    node.attrs?.["aria-level"] ??
    node.props["aria-level"];
  if (prop?.kind === "number") return prop.value;
  if (prop?.kind === "string") {
    const parsed = Number(prop.value.trim());
    if (Number.isFinite(parsed)) return parsed;
  }

  for (const attr of node.debug?.dataAttrs ?? []) {
    const match = /^a11y-level-(-?\d+)$/.exec(attr);
    if (match) {
      return Number(match[1]);
    }
  }
  return undefined;
}

function resolveTabIndex(node: IrNode): "negative" | "focusable" | undefined {
  const prop = node.attrs?.["data-a11y-tabindex"] ?? node.props["data-a11y-tabindex"];
  if (prop?.kind === "number") return prop.value < 0 ? "negative" : "focusable";
  if (prop?.kind === "string") {
    const parsed = Number(prop.value.trim());
    if (Number.isFinite(parsed)) return parsed < 0 ? "negative" : "focusable";
  }

  const attrs = getDataAttrSet(node);
  if (attrs.has("a11y-tabindex-negative")) return "negative";
  if (attrs.has("a11y-tabindex-focusable")) return "focusable";
  return undefined;
}

function hasA11yLabel(node: IrNode): boolean {
  const prop =
    node.attrs?.["data-a11y-label"] ??
    node.props["data-a11y-label"] ??
    node.attrs?.["aria-label"] ??
    node.props["aria-label"] ??
    node.attrs?.["data-a11y-labelledby"] ??
    node.props["data-a11y-labelledby"] ??
    node.attrs?.["aria-labelledby"] ??
    node.props["aria-labelledby"];
  if (prop) {
    if (prop.kind === "string") return prop.value.trim().length > 0;
    return true;
  }
  const attrs = getDataAttrSet(node);
  return attrs.has("a11y-label") || attrs.has("a11y-labelledby");
}

function isNonEmptyLabelProp(val: IrValue | undefined): boolean {
  if (!val) return false;
  if (val.kind === "string") return val.value.trim().length > 0;
  return (
    val.kind === "state" ||
    val.kind === "expr" ||
    val.kind === "loop_item" ||
    val.kind === "param" ||
    val.kind === "route_pathname" ||
    val.kind === "route_hash" ||
    val.kind === "route_query" ||
    val.kind === "theme_name"
  );
}

function hasAccessibleName(node: IrNode): boolean {
  if (hasA11yLabel(node)) return true;
  if (isNonEmptyLabelProp(node.props.label)) return true;
  if (isNonEmptyLabelProp(node.props.placeholder)) return true;
  return hasVisibleTextContent(node.children);
}

function hasVisibleTextContent(children: readonly IrChild[]): boolean {
  for (const child of children) {
    if (child.kind === "text") {
      if (child.value.trim().length > 0) return true;
      continue;
    }
    if (child.kind !== "node") {
      return true;
    }
    if (resolveA11yBool(child.node, "hidden") === true) {
      continue;
    }
    if (hasA11yLabel(child.node)) return true;
    if (hasVisibleTextContent(child.node.children)) return true;
  }
  return false;
}

function isNodeFocusable(node: IrNode): boolean {
  if (node.props.disabled?.kind === "boolean" && node.props.disabled.value) {
    return false;
  }
  if (resolveA11yBool(node, "disabled") === true) {
    return false;
  }
  const tabIndex = resolveTabIndex(node);
  if (tabIndex === "negative") return false;
  if (tabIndex === "focusable") return true;

  if (INTERACTIVE_PRIMITIVE_TAGS.has(node.tag)) return true;
  const role = resolveA11yRole(node);
  return role !== undefined && INTERACTIVE_ARIA_ROLES.has(role);
}

function hasFocusableDescendant(root: IrNode): boolean {
  for (const child of collectNestedIrNodes(root)) {
    if (resolveA11yBool(child, "hidden") === true) continue;
    if (isNodeFocusable(child)) return true;
    if (hasFocusableDescendant(child)) return true;
  }
  return false;
}

function collectNestedIrNodes(node: IrNode): IrNode[] {
  const out: IrNode[] = [];
  for (const child of node.children) {
    if (child.kind === "node") out.push(child.node);
  }
  for (const val of Object.values(node.props)) {
    if (val.kind === "node") {
      out.push(val.node);
    } else if (val.kind === "table_spec") {
      for (const col of val.columns) {
        if (col.header_node) out.push(col.header_node);
        if (col.cell) out.push(col.cell);
        if (col.static_cells) out.push(...col.static_cells);
      }
    } else if (val.kind === "pane_grid_spec") {
      for (const pane of val.panes) {
        out.push(pane.body);
      }
    }
  }
  return out;
}
