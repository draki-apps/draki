import type {
  CompiledStyleRule,
  CssDeclaration,
  CssRuleSelector,
  InteractionState,
} from "@draki/core";
import * as lightningcss from "lightningcss";

export interface ParsedTailwindCss {
  themeVars: Map<string, string>;
  darkThemeVars: Map<string, string>;
  rulesByToken: Map<string, Array<{ order: number; rule: CompiledStyleRule }>>;
  errorsByToken: Map<string, string>;
}

function buildLineOffsets(src: string): number[] {
  const offsets: number[] = [0];
  for (let i = 0; i < src.length; i++) {
    if (src.charCodeAt(i) === 10 /* \n */) {
      offsets.push(i + 1);
    }
  }
  return offsets;
}

function offsetFromLoc(
  lineOffsets: readonly number[],
  loc: { line: number; column: number } | undefined,
): number {
  if (!loc) return -1;
  const lineStart = lineOffsets[loc.line] ?? 0;
  return lineStart + Math.max(0, loc.column - 1);
}

/**
 * Extracts the top-level `{ ... }` body starting at or after `startIdx` in normalized CSS,
 * returning only direct `property: value` declarations (skipping nested `{ ... }` at-rules).
 */
function extractDirectDeclarationsFromSlice(css: string, startIdx: number): CssDeclaration[] {
  if (startIdx < 0 || startIdx >= css.length) return [];

  // Advance to the opening `{` of this rule (respecting strings and parens).
  // If we encounter `}` before `{`, `startIdx` is already inside a `{ ... }` block.
  let i = startIdx;
  let parenDepth = 0;
  let quote: string | null = null;
  let alreadyInsideBlock = false;
  while (i < css.length) {
    const ch = css[i]!;
    if (quote) {
      if (ch === "\\" && i + 1 < css.length) {
        i += 2;
        continue;
      }
      if (ch === quote) quote = null;
    } else if (ch === "\\" && i + 1 < css.length) {
      i += 2;
      continue;
    } else if (ch === "'" || ch === '"') {
      quote = ch;
    } else if (ch === "(") {
      parenDepth++;
    } else if (ch === ")") {
      parenDepth = Math.max(0, parenDepth - 1);
    } else if (ch === "{" && parenDepth === 0) {
      break;
    } else if (ch === "}" && parenDepth === 0) {
      alreadyInsideBlock = true;
      break;
    }
    i++;
  }
  if (!alreadyInsideBlock) {
    if (i >= css.length || css[i] !== "{") return [];
    i++;
  } else {
    i = startIdx;
  }

  // Scan inside `{ ... }` collecting top-level declarations and skipping nested blocks.
  const decls: CssDeclaration[] = [];
  let stmtStart = i;
  let braceDepth = 0;
  parenDepth = 0;
  quote = null;

  const flushStmt = (rawStmt: string): void => {
    const trimmed = rawStmt.trim();
    if (trimmed.length === 0 || trimmed.startsWith("@")) return;
    const colon = trimmed.indexOf(":");
    if (colon <= 0) return;
    const property = trimmed.slice(0, colon).trim();
    const value = trimmed.slice(colon + 1).trim().replace(/\s*!important\s*$/i, "").trim();
    if (property.length > 0) {
      decls.push({ property, value });
    }
  };

  while (i < css.length) {
    const ch = css[i]!;
    if (quote) {
      if (ch === "\\" && i + 1 < css.length) {
        i += 2;
        continue;
      }
      if (ch === quote) quote = null;
      i++;
      continue;
    }
    if (ch === "\\" && i + 1 < css.length) {
      i += 2;
      continue;
    }
    if (ch === "'" || ch === '"') {
      quote = ch;
      i++;
      continue;
    }
    if (ch === "(") {
      parenDepth++;
      i++;
      continue;
    }
    if (ch === ")") {
      parenDepth = Math.max(0, parenDepth - 1);
      i++;
      continue;
    }
    if (ch === "{") {
      braceDepth++;
      i++;
      continue;
    }
    if (ch === "}") {
      if (braceDepth === 0) {
        flushStmt(css.slice(stmtStart, i));
        break;
      }
      braceDepth--;
      if (braceDepth === 0) {
        // Finished a nested `@supports { ... }` or nested rule block; reset statement start.
        stmtStart = i + 1;
      }
      i++;
      continue;
    }
    if (ch === ";" && braceDepth === 0 && parenDepth === 0) {
      flushStmt(css.slice(stmtStart, i));
      stmtStart = i + 1;
    }
    i++;
  }

  return decls;
}

/**
 * Extracts declarations from a LightningCSS `style` rule including any nested
 * `@supports (...) { ... }` progressive-enhancement blocks in source order.
 */
interface CssSourceLoc {
  line: number;
  column: number;
}

interface NestedCssRule {
  type?: string;
  value?: {
    loc?: CssSourceLoc;
    rules?: NestedCssRule[];
    selectors?: unknown[];
    name?: string | string[];
    query?: unknown;
  };
}

function extractRuleDeclarations(
  css: string,
  lineOffsets: readonly number[],
  styleRuleValue: { loc?: CssSourceLoc; rules?: NestedCssRule[] },
): CssDeclaration[] {
  const decls = extractDirectDeclarationsFromSlice(css, offsetFromLoc(lineOffsets, styleRuleValue.loc));

  const walkNested = (nestedRules: readonly NestedCssRule[] | undefined): void => {
    if (!Array.isArray(nestedRules)) return;
    for (const sub of nestedRules) {
      if (sub.type === "style" || sub.type === "supports" || sub.type === "media") {
        decls.push(
          ...extractDirectDeclarationsFromSlice(css, offsetFromLoc(lineOffsets, sub.value?.loc)),
        );
        walkNested(sub.value?.rules);
      }
    }
  };
  walkNested(styleRuleValue.rules);

  // Mark Tailwind v4's bundled secondary defaults as optional so e.g. `text-sm` works on
  // `<Button>` (which allows `size` but not `line_height`) and `truncate` works on primitives
  // that allow `truncate` without requiring standalone `clip` or `wrapping`.
  let hasFontSize = false;
  let hasTransitionProp = false;
  let hasTextOverflow = false;
  for (let i = 0; i < decls.length; i++) {
    const prop = decls[i]!.property;
    if (prop === "font-size") hasFontSize = true;
    else if (prop === "transition-property") hasTransitionProp = true;
    else if (prop === "text-overflow") hasTextOverflow = true;
  }

  if (hasFontSize || hasTransitionProp || hasTextOverflow) {
    for (let i = 0; i < decls.length; i++) {
      const d = decls[i]!;
      if (hasFontSize && d.property === "line-height" && d.value.includes("--tw-leading")) {
        d.optional = true;
      }
      if (
        hasTransitionProp &&
        ((d.property === "transition-duration" && d.value.includes("--default-transition-duration")) ||
          (d.property === "transition-timing-function" &&
            d.value.includes("--default-transition-timing-function")))
      ) {
        d.optional = true;
      }
      if (hasTextOverflow && (d.property === "overflow" || d.property === "white-space")) {
        d.optional = true;
      }
    }
  }

  return decls;
}

interface SelectorAstComponent {
  type?: string;
  name?: string;
  kind?: string;
  value?: string;
  selectors?: unknown[][];
  argument?: unknown;
  operation?: { operator?: string; value?: unknown };
}

function isRootAnchorComponent(comp: SelectorAstComponent): boolean {
  if (comp.type === "pseudo-class" && (comp.kind === "root" || comp.kind === "host")) {
    return true;
  }
  if (comp.type === "type" && comp.name?.toLowerCase() === "html") {
    return true;
  }
  return false;
}

function isLightScopeMarker(comp: SelectorAstComponent): boolean {
  if (comp.type === "class" && comp.name === "light") return true;
  if (comp.type === "attribute") {
    const attrName = comp.name?.toLowerCase() ?? "";
    if (attrName === "data-draki-light") {
      return !(
        comp.operation?.operator === "equal" &&
        String(comp.operation.value).toLowerCase() === "false"
      );
    }
    if (
      (attrName === "data-theme" ||
        attrName === "data-mode" ||
        attrName === "data-color-scheme") &&
      comp.operation?.operator === "equal" &&
      String(comp.operation.value).toLowerCase() === "light"
    ) {
      return true;
    }
  }
  return false;
}

function isDarkScopeMarker(comp: SelectorAstComponent): boolean {
  if (comp.type === "class" && comp.name === "dark") return true;
  if (comp.type === "attribute") {
    const attrName = comp.name?.toLowerCase() ?? "";
    if (attrName === "data-draki-dark") {
      return !(
        comp.operation?.operator === "equal" &&
        String(comp.operation.value).toLowerCase() === "false"
      );
    }
    if (
      (attrName === "data-theme" ||
        attrName === "data-mode" ||
        attrName === "data-color-scheme") &&
      comp.operation?.operator === "equal" &&
      String(comp.operation.value).toLowerCase() === "dark"
    ) {
      return true;
    }
  }
  return false;
}

/**
 * Classifies a theme variable scope selector (e.g. `:root`, `:host`, `html`, `.dark`,
 * `[data-draki-dark]`, `:root.dark`, `html.dark`, `[data-theme="dark"]`, `:where(.dark)`).
 * Returns `"light"` or `"dark"` when the selector is strictly a root/theme scope selector,
 * or `null` when it is a regular utility/component selector.
 */
function classifyThemeScopeSelector(
  sel: unknown,
  mediaDark: boolean,
): "light" | "dark" | null {
  if (!Array.isArray(sel) || sel.length === 0) return null;

  let sawRootAnchor = false;
  let sawLightMarker = false;
  let sawDarkMarker = false;

  for (const raw of sel) {
    const comp = raw as SelectorAstComponent | undefined;
    if (!comp) return null;

    if (isRootAnchorComponent(comp)) {
      sawRootAnchor = true;
      continue;
    }
    if (isLightScopeMarker(comp)) {
      sawLightMarker = true;
      continue;
    }
    if (isDarkScopeMarker(comp)) {
      sawDarkMarker = true;
      continue;
    }
    if (
      comp.type === "pseudo-class" &&
      (comp.kind === "where" || comp.kind === "is") &&
      Array.isArray(comp.selectors) &&
      comp.selectors.length > 0
    ) {
      let allDark = true;
      let allLight = true;
      for (const inner of comp.selectors) {
        const cls = classifyThemeScopeSelector(inner, false);
        if (cls !== "dark") allDark = false;
        if (cls !== "light") allLight = false;
      }
      if (allDark) {
        sawDarkMarker = true;
        continue;
      }
      if (allLight) {
        sawRootAnchor = true;
        continue;
      }
    }
    return null;
  }

  if (sawDarkMarker && sawLightMarker) return null;
  if (sawDarkMarker) return "dark";
  if (sawLightMarker) return "light";
  if (sawRootAnchor) return mediaDark ? "dark" : "light";
  return null;
}

function isDarkVariantBranch(branch: unknown): boolean {
  if (!Array.isArray(branch) || branch.length === 0) return false;
  if (classifyThemeScopeSelector(branch, false) === "dark") return true;

  // Match `.dark *`, `[data-draki-dark] *`, `:root.dark *`, `[data-theme="dark"] *`
  // emitted by `@custom-variant dark (&:where(.dark, .dark *));` or `(&:is(.dark *));`.
  if (branch.length >= 3) {
    const last = branch[branch.length - 1] as SelectorAstComponent | undefined;
    const prev = branch[branch.length - 2] as SelectorAstComponent | undefined;
    if (
      last?.type === "universal" &&
      prev?.type === "combinator" &&
      prev.value === "descendant"
    ) {
      return classifyThemeScopeSelector(branch.slice(0, -2), false) === "dark";
    }
  }
  return false;
}

function parseMediaContext(
  mediaValue: NestedCssRule["value"],
  inheritedDark: boolean,
): { dark: boolean; unsupportedMedia?: string } {
  const query = mediaValue?.query as { mediaQueries?: unknown[] } | undefined;
  const queries = query?.mediaQueries;
  if (!Array.isArray(queries) || queries.length !== 1) {
    return { dark: inheritedDark, unsupportedMedia: "complex @media query" };
  }
  const q = queries[0] as {
    qualifier?: unknown;
    mediaType?: string;
    condition?: {
      type?: string;
      value?: {
        type?: string;
        name?: string;
        value?: { type?: string; value?: string };
      };
    };
  };
  if (q.qualifier !== null || (q.mediaType !== "all" && q.mediaType !== "screen")) {
    return { dark: inheritedDark, unsupportedMedia: `@media ${q.mediaType}` };
  }
  const cond = q.condition;
  if (cond?.type === "feature" && cond.value?.type === "plain") {
    const name = cond.value.name;
    const ident = cond.value.value?.type === "ident" ? cond.value.value.value : undefined;
    // Tailwind v4 wraps `:hover` utilities in `@media (hover: hover)`.
    if (name === "hover" && ident === "hover") {
      return { dark: inheritedDark };
    }
    if (name === "prefers-color-scheme" && ident === "dark") {
      return { dark: true };
    }
  }
  const featureName = cond?.value?.name ?? cond?.type ?? "media";
  return { dark: inheritedDark, unsupportedMedia: `@media (${featureName})` };
}

function parseUtilitySelector(
  selectorComponents: unknown,
  mediaDark: boolean,
  unsupportedMedia?: string,
): { token: string; selector?: CssRuleSelector; error?: string } | null {
  if (!Array.isArray(selectorComponents) || selectorComponents.length === 0) return null;

  let components = selectorComponents as SelectorAstComponent[];
  let token: string | undefined;
  let dark = mediaDark;
  let state: InteractionState | undefined;
  let dataAttr: string | undefined;
  let dataValue: string | undefined;
  let errorReason: string | undefined;

  // Support `@custom-variant dark (.dark &);` / `.dark .my-utility` ancestor dark prefixes.
  const firstCombIdx = components.findIndex((c) => c?.type === "combinator");
  if (
    firstCombIdx > 0 &&
    components[firstCombIdx]?.value === "descendant" &&
    classifyThemeScopeSelector(components.slice(0, firstCombIdx), false) === "dark"
  ) {
    dark = true;
    components = components.slice(firstCombIdx + 1);
  }

  const recordError = (reason: string): void => {
    errorReason ??= reason;
  };

  for (const comp of components) {
    if (comp.type === "class") {
      if (token !== undefined) recordError(`chained class ".${comp.name}"`);
      else token = comp.name;
      continue;
    }

    if (comp.type === "pseudo-class") {
      if (comp.kind === "hover" || comp.kind === "active" || comp.kind === "disabled") {
        const mapped: InteractionState =
          comp.kind === "hover" ? "hovered" : comp.kind === "active" ? "pressed" : "disabled";
        if (state && state !== mapped) {
          recordError(`stacked interactive pseudo-classes :${comp.kind}`);
        } else {
          state = mapped;
        }
        continue;
      }

      if (comp.kind === "where" || comp.kind === "is") {
        const innerSels = comp.selectors;
        if (
          Array.isArray(innerSels) &&
          innerSels.length > 0 &&
          innerSels.every((branch) => isDarkVariantBranch(branch))
        ) {
          dark = true;
          continue;
        }
        recordError(`:${comp.kind}(...)`);
        continue;
      }

      recordError(`:${comp.kind}`);
      continue;
    }

    if (comp.type === "attribute") {
      const attrName = comp.name ?? "";
      if (attrName === "data-draki-dark") {
        dark = true;
        continue;
      }
      if (!attrName.startsWith("data-")) {
        recordError(`[${attrName}]`);
        continue;
      }
      if (dataAttr !== undefined) {
        recordError(`duplicate data attribute [${attrName}]`);
        continue;
      }
      dataAttr = attrName.slice(5);
      if (comp.operation) {
        if (comp.operation.operator !== "equal") {
          recordError(`[${attrName} ${comp.operation.operator} ...]`);
          continue;
        }
        dataValue = String(comp.operation.value);
      }
      continue;
    }

    recordError(comp.type ?? "selector");
  }

  if (!token) return null;
  if (!errorReason && unsupportedMedia) {
    errorReason = unsupportedMedia;
  }

  if (errorReason) {
    return {
      token,
      error:
        `Unsupported Tailwind variant/selector (${errorReason}) in class "${token}". ` +
        `Supported variants: dark:, hover:, active:, disabled:, data-[...]:.`,
    };
  }

  return {
    token,
    selector: {
      ...(dark ? { dark: true } : {}),
      ...(state ? { state } : {}),
      ...(dataAttr !== undefined ? { dataAttr } : {}),
      ...(dataValue !== undefined ? { dataValue } : {}),
    },
  };
}

/**
 * Parses compiled Tailwind CSS v4 output using Rust `lightningcss` into light/dark
 * theme variables and cascade-ordered `CompiledStyleRule` entries indexed by token.
 */
export function parseCompiledTailwindCss(rawCss: string): ParsedTailwindCss {
  const lineOffsets = buildLineOffsets(rawCss);
  const themeVars = new Map<string, string>();
  const darkThemeVars = new Map<string, string>();
  const rulesByToken = new Map<string, Array<{ order: number; rule: CompiledStyleRule }>>();
  const errorsByToken = new Map<string, string>();
  let orderCounter = 0;

  let ast: { rules?: NestedCssRule[] } | undefined;
  lightningcss.transform({
    filename: "draki-tailwind.css",
    code: Buffer.from(rawCss),
    minify: false,
    visitor: {
      StyleSheet(sheet) {
        ast = sheet as { rules?: NestedCssRule[] };
      },
    },
  });

  if (!ast || !Array.isArray(ast.rules)) {
    return { themeVars, darkThemeVars, rulesByToken, errorsByToken };
  }

  const walkRules = (
    rules: NestedCssRule[],
    layerName: string | null,
    mediaDark: boolean,
    unsupportedMedia?: string,
  ): void => {
    for (const rule of rules) {
      if (rule.type === "layer-block") {
        const name = Array.isArray(rule.value?.name) ? rule.value.name.join(".") : null;
        // Skip Tailwind's `@layer properties` browser-fallback reset block (we read `@property` directly).
        if (name === "properties") continue;
        walkRules(rule.value?.rules ?? [], name ?? layerName, mediaDark, unsupportedMedia);
        continue;
      }

      if (rule.type === "property") {
        const propName = rule.value?.name;
        if (typeof propName === "string" && propName.startsWith("--")) {
          const decls = extractDirectDeclarationsFromSlice(
            rawCss,
            offsetFromLoc(lineOffsets, rule.value?.loc),
          );
          const initDecl = decls.find((d) => d.property === "initial-value");
          if (initDecl && !themeVars.has(propName)) {
            themeVars.set(propName, initDecl.value);
          }
        }
        continue;
      }

      if (rule.type === "media") {
        const ctx = parseMediaContext(rule.value, mediaDark);
        walkRules(
          rule.value?.rules ?? [],
          layerName,
          ctx.dark,
          unsupportedMedia ?? ctx.unsupportedMedia,
        );
        continue;
      }

      if (rule.type === "supports") {
        walkRules(rule.value?.rules ?? [], layerName, mediaDark, unsupportedMedia);
        continue;
      }

      if (rule.type === "style") {
        const selectors = rule.value?.selectors;
        if (!Array.isArray(selectors) || !rule.value) continue;

        let sawLightScope = false;
        let sawDarkScope = false;
        const utilitySelectors: unknown[] = [];

        for (const sel of selectors) {
          const scope = classifyThemeScopeSelector(sel, mediaDark);
          if (scope === "light") {
            sawLightScope = true;
          } else if (scope === "dark") {
            sawDarkScope = true;
          } else {
            utilitySelectors.push(sel);
          }
        }

        let cachedDecls: CssDeclaration[] | undefined;
        const getDecls = (): CssDeclaration[] =>
          (cachedDecls ??= extractRuleDeclarations(rawCss, lineOffsets, rule.value!));

        if (!unsupportedMedia && (sawLightScope || sawDarkScope)) {
          for (const d of getDecls()) {
            if (!d.property.startsWith("--")) continue;
            if (sawLightScope) {
              themeVars.set(d.property, d.value);
            }
            if (sawDarkScope) {
              darkThemeVars.set(d.property, d.value);
            }
          }
        }

        if (utilitySelectors.length === 0) continue;

        // Skip keyframes/base resets outside utilities & unlayered user rules.
        if (layerName === "base" || layerName === "theme") continue;

        const decls = getDecls();
        for (const selComponents of utilitySelectors) {
          const parsedSel = parseUtilitySelector(selComponents, mediaDark, unsupportedMedia);
          if (!parsedSel) continue;
          if (parsedSel.error) {
            if (!errorsByToken.has(parsedSel.token)) {
              errorsByToken.set(parsedSel.token, parsedSel.error);
            }
            continue;
          }
          const entry = rulesByToken.get(parsedSel.token) ?? [];
          entry.push({
            order: orderCounter++,
            rule: {
              token: parsedSel.token,
              selector: parsedSel.selector!,
              declarations: decls,
            },
          });
          rulesByToken.set(parsedSel.token, entry);
        }
      }
    }
  };

  walkRules(ast.rules, null, false, undefined);

  return { themeVars, darkThemeVars, rulesByToken, errorsByToken };
}
