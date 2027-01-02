import type {
  CompiledStyleRule,
  CssDeclaration,
  CssRuleSelector,
  InteractionState,
} from "@draki/core";

export interface ParsedTailwindCss {
  themeVars: Map<string, string>;
  darkThemeVars: Map<string, string>;
  rulesByToken: Map<string, Array<{ order: number; rule: CompiledStyleRule }>>;
  errorsByToken: Map<string, string>;
}

const EMPTY_SELECTOR: CssRuleSelector = Object.freeze({});
const DARK_ONLY_SELECTOR: CssRuleSelector = Object.freeze({ dark: true });

function isHexCode(c: number): boolean {
  return (
    (c >= 48 && c <= 57) || // 0-9
    (c >= 65 && c <= 70) || // A-F
    (c >= 97 && c <= 102) // a-f
  );
}

function isSimpleIdentCode(c: number): boolean {
  return (
    (c >= 97 && c <= 122) || // a-z
    (c >= 65 && c <= 90) || // A-Z
    (c >= 48 && c <= 57) || // 0-9
    c === 45 || // -
    c === 95 || // _
    c >= 128 // non-ASCII UTF-16 code unit
  );
}

/**
 * Unescapes a CSS identifier per CSS Syntax Level 3 §4.3.7.
 * Zero-allocation fast path when no backslash escape is present.
 */
function unescapeCssIdent(raw: string): string {
  const firstSlash = raw.indexOf("\\");
  if (firstSlash === -1) return raw;

  const len = raw.length;
  let out = raw.slice(0, firstSlash);
  let i = firstSlash;

  while (i < len) {
    const ch = raw.charCodeAt(i);
    if (ch !== 92 /* \ */ || i + 1 >= len) {
      const nextSlash = raw.indexOf("\\", i + 1);
      if (nextSlash === -1) {
        out += raw.slice(i);
        break;
      }
      out += raw.slice(i, nextSlash);
      i = nextSlash;
      continue;
    }

    const nextCode = raw.charCodeAt(i + 1);
    if (isHexCode(nextCode)) {
      let hexEnd = i + 2;
      const maxHex = Math.min(len, i + 7);
      while (hexEnd < maxHex && isHexCode(raw.charCodeAt(hexEnd))) {
        hexEnd++;
      }
      const cp = Number.parseInt(raw.slice(i + 1, hexEnd), 16);
      if (cp === 0 || cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) {
        out += "\uFFFD";
      } else {
        out += String.fromCodePoint(cp);
      }
      // CSS hex escapes consume at most one trailing ASCII whitespace (or CRLF pair).
      if (hexEnd < len) {
        const ws = raw.charCodeAt(hexEnd);
        if (ws === 13 /* \r */ && hexEnd + 1 < len && raw.charCodeAt(hexEnd + 1) === 10 /* \n */) {
          hexEnd += 2;
        } else if (ws === 32 || ws === 9 || ws === 10 || ws === 13 || ws === 12) {
          hexEnd += 1;
        }
      }
      i = hexEnd;
      continue;
    }

    out += raw[i + 1]!;
    i += 2;
  }

  return out;
}

function unescapeCssString(raw: string): string {
  if (raw.length < 2) return raw;
  const q = raw.charCodeAt(0);
  const inner =
    (q === 34 || q === 39) && raw.charCodeAt(raw.length - 1) === q
      ? raw.slice(1, -1)
      : raw;
  return unescapeCssIdent(inner);
}

function skipWsAndComments(css: string, pos: number, end: number): number {
  let i = pos;
  while (i < end) {
    const c = css.charCodeAt(i);
    if (c <= 32) {
      i++;
      continue;
    }
    if (c === 47 /* / */ && i + 1 < end && css.charCodeAt(i + 1) === 42 /* * */) {
      const closeIdx = css.indexOf("*/", i + 2);
      if (closeIdx === -1 || closeIdx >= end) return end;
      i = closeIdx + 2;
      continue;
    }
    break;
  }
  return i;
}

function stripInlineComments(slice: string): string {
  if (!slice.includes("/*")) return slice;
  let out = "";
  let i = 0;
  let quote = 0;
  while (i < slice.length) {
    const c = slice.charCodeAt(i);
    if (quote !== 0) {
      if (c === 92 /* \ */ && i + 1 < slice.length) {
        out += slice.slice(i, i + 2);
        i += 2;
        continue;
      }
      if (c === quote) quote = 0;
      out += slice[i]!;
      i++;
      continue;
    }
    if (c === 34 /* " */ || c === 39 /* ' */) {
      quote = c;
      out += slice[i]!;
      i++;
      continue;
    }
    if (c === 47 /* / */ && i + 1 < slice.length && slice.charCodeAt(i + 1) === 42 /* * */) {
      const endIdx = slice.indexOf("*/", i + 2);
      if (endIdx === -1) break;
      out += " ";
      i = endIdx + 2;
      continue;
    }
    out += slice[i]!;
    i++;
  }
  return out;
}

function findMatchingBrace(css: string, openBraceIdx: number, end: number): number {
  let i = openBraceIdx + 1;
  let depth = 1;
  let quote = 0;

  while (i < end) {
    const c = css.charCodeAt(i);
    if (quote !== 0) {
      if (c === 92 /* \ */ && i + 1 < end) {
        i += 2;
        continue;
      }
      if (c === quote) quote = 0;
      i++;
      continue;
    }
    if (c === 92 /* \ */ && i + 1 < end) {
      i += 2;
      continue;
    }
    if (c === 34 /* " */ || c === 39 /* ' */) {
      quote = c;
      i++;
      continue;
    }
    if (c === 47 /* / */ && i + 1 < end && css.charCodeAt(i + 1) === 42 /* * */) {
      const closeComment = css.indexOf("*/", i + 2);
      if (closeComment === -1 || closeComment >= end) return -1;
      i = closeComment + 2;
      continue;
    }
    if (c === 123 /* { */) {
      depth++;
    } else if (c === 125 /* } */) {
      depth--;
      if (depth === 0) return i;
    }
    i++;
  }
  return -1;
}

function stripTrailingImportant(rawVal: string): string {
  const bangIdx = rawVal.lastIndexOf("!");
  if (bangIdx === -1) return rawVal;
  const suffix = rawVal.slice(bangIdx + 1).trim();
  if (suffix.length === 9 && suffix.toLowerCase() === "important") {
    return rawVal.slice(0, bangIdx).trimEnd();
  }
  return rawVal;
}

function flushDeclarationSlice(
  css: string,
  stmtStart: number,
  stmtEnd: number,
  hasComment: boolean,
  decls: CssDeclaration[],
): void {
  let s = stmtStart;
  let e = stmtEnd;
  while (s < e && css.charCodeAt(s) <= 32) s++;
  while (e > s && css.charCodeAt(e - 1) <= 32) e--;
  if (s >= e) return;

  const raw = hasComment ? stripInlineComments(css.slice(s, e)).trim() : css.slice(s, e);
  if (raw.length === 0 || raw.charCodeAt(0) === 64 /* @ */) return;

  const colon = raw.indexOf(":");
  if (colon <= 0) return;

  let pEnd = colon;
  while (pEnd > 0 && raw.charCodeAt(pEnd - 1) <= 32) pEnd--;
  if (pEnd === 0) return;
  const property = raw.slice(0, pEnd);

  let vStart = colon + 1;
  let vEnd = raw.length;
  while (vStart < vEnd && raw.charCodeAt(vStart) <= 32) vStart++;
  while (vEnd > vStart && raw.charCodeAt(vEnd - 1) <= 32) vEnd--;
  const value = stripTrailingImportant(raw.slice(vStart, vEnd));

  decls.push({ property, value });
}

/**
 * Fast-path extractor for `@property --tw-* { ... }` blocks: scans only for `initial-value`
 * without allocating `CssDeclaration` objects for `syntax` or `inherits`.
 */
function extractInitialValueFromPropertyBlock(
  css: string,
  bodyStart: number,
  bodyEnd: number,
): string | undefined {
  let i = bodyStart;
  let stmtStart = bodyStart;
  let quote = 0;
  let parenDepth = 0;

  while (i <= bodyEnd) {
    const atEnd = i === bodyEnd;
    const c = atEnd ? 59 /* ; */ : css.charCodeAt(i);

    if (!atEnd) {
      if (quote !== 0) {
        if (c === 92 /* \ */ && i + 1 < bodyEnd) {
          i += 2;
          continue;
        }
        if (c === quote) quote = 0;
        i++;
        continue;
      }
      if (c === 34 || c === 39) {
        quote = c;
        i++;
        continue;
      }
      if (c === 47 && i + 1 < bodyEnd && css.charCodeAt(i + 1) === 42) {
        const closeIdx = css.indexOf("*/", i + 2);
        i = closeIdx === -1 || closeIdx >= bodyEnd ? bodyEnd : closeIdx + 2;
        continue;
      }
      if (c === 40 /* ( */) {
        parenDepth++;
        i++;
        continue;
      }
      if (c === 41 /* ) */) {
        if (parenDepth > 0) parenDepth--;
        i++;
        continue;
      }
    }

    if (atEnd || (c === 59 /* ; */ && parenDepth === 0)) {
      const s = skipWsAndComments(css, stmtStart, i);
      if (i - s >= 14 && css.startsWith("initial-value", s)) {
        const colon = css.indexOf(":", s + 13);
        if (colon !== -1 && colon < i) {
          let vs = colon + 1;
          let ve = i;
          while (vs < ve && css.charCodeAt(vs) <= 32) vs++;
          while (ve > vs && css.charCodeAt(ve - 1) <= 32) ve--;
          return stripTrailingImportant(stripInlineComments(css.slice(vs, ve)).trim());
        }
      }
      stmtStart = i + 1;
    }
    i++;
  }
  return undefined;
}

/**
 * Collects direct `property: value` declarations from `[bodyStart, bodyEnd)` first,
 * followed by declarations from any nested `@supports` / `@media` / `& .child` blocks
 * in source order, then marks Tailwind v4's bundled optional secondary declarations.
 */
function collectStyleBlockDeclarationsInto(
  css: string,
  bodyStart: number,
  bodyEnd: number,
  decls: CssDeclaration[],
): void {
  let i = bodyStart;
  let stmtStart = bodyStart;
  let quote = 0;
  let parenDepth = 0;
  let stmtHasComment = false;
  let nestedRanges: Array<[number, number]> | undefined;

  while (i < bodyEnd) {
    const c = css.charCodeAt(i);
    if (quote !== 0) {
      if (c === 92 /* \ */ && i + 1 < bodyEnd) {
        i += 2;
        continue;
      }
      if (c === quote) quote = 0;
      i++;
      continue;
    }
    if (c === 92 /* \ */ && i + 1 < bodyEnd) {
      i += 2;
      continue;
    }
    if (c === 34 /* " */ || c === 39 /* ' */) {
      quote = c;
      i++;
      continue;
    }
    if (c === 47 /* / */ && i + 1 < bodyEnd && css.charCodeAt(i + 1) === 42 /* * */) {
      stmtHasComment = true;
      const closeComment = css.indexOf("*/", i + 2);
      if (closeComment === -1 || closeComment >= bodyEnd) break;
      i = closeComment + 2;
      continue;
    }
    if (c === 40 /* ( */) {
      parenDepth++;
      i++;
      continue;
    }
    if (c === 41 /* ) */) {
      if (parenDepth > 0) parenDepth--;
      i++;
      continue;
    }
    if (c === 123 /* { */ && parenDepth === 0) {
      const subEnd = findMatchingBrace(css, i, bodyEnd);
      if (subEnd === -1) break;
      (nestedRanges ??= []).push([i + 1, subEnd]);
      i = subEnd + 1;
      stmtStart = i;
      stmtHasComment = false;
      continue;
    }
    if (c === 59 /* ; */ && parenDepth === 0) {
      flushDeclarationSlice(css, stmtStart, i, stmtHasComment, decls);
      stmtStart = i + 1;
      stmtHasComment = false;
    }
    i++;
  }

  if (stmtStart < bodyEnd) {
    flushDeclarationSlice(css, stmtStart, bodyEnd, stmtHasComment, decls);
  }

  if (nestedRanges) {
    for (let r = 0; r < nestedRanges.length; r++) {
      const [subStart, subEnd] = nestedRanges[r]!;
      collectStyleBlockDeclarationsInto(css, subStart, subEnd, decls);
    }
  }
}

function extractStyleRuleDeclarations(
  css: string,
  bodyStart: number,
  bodyEnd: number,
): CssDeclaration[] {
  const decls: CssDeclaration[] = [];
  collectStyleBlockDeclarationsInto(css, bodyStart, bodyEnd, decls);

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
        ((d.property === "transition-duration" &&
          d.value.includes("--default-transition-duration")) ||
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

/**
 * Zero-AST fast path for single-class utility selectors (`.w-full`, `.p-4`, `.bg-\[\#123456\]`,
 * `.font-\[\'JetBrains_Mono\'\]`). Returns `null` if the selector contains pseudo-classes,
 * attributes, combinators, commas, comments, or `.dark`/`.light` theme scope classes.
 */
function tryParseSimpleClassSelector(
  css: string,
  selStart: number,
  selEnd: number,
): string | null {
  let s = selStart;
  let e = selEnd;
  while (s < e && css.charCodeAt(s) <= 32) s++;
  while (e > s && css.charCodeAt(e - 1) <= 32) e--;
  if (e - s < 2 || css.charCodeAt(s) !== 46 /* . */) return null;

  let hasEscape = false;
  let i = s + 1;
  while (i < e) {
    const c = css.charCodeAt(i);
    if (isSimpleIdentCode(c)) {
      i++;
      continue;
    }
    if (c === 92 /* \ */ && i + 1 < e) {
      hasEscape = true;
      if (isHexCode(css.charCodeAt(i + 1))) {
        // Defer hex code-point escapes (e.g. `.\32 xl\:p-4`) to general selector parser.
        return null;
      }
      i += 2;
      continue;
    }
    return null;
  }

  const rawIdent = css.slice(s + 1, e);
  const token = hasEscape ? unescapeCssIdent(rawIdent) : rawIdent;
  if (token.length === 0 || token === "dark" || token === "light") return null;
  return token;
}

interface SelectorAstComponent {
  type: string;
  name?: string;
  kind?: string;
  value?: string;
  selectors?: SelectorAstComponent[][];
  operation?: { operator: string; value: string };
}

function splitTopLevelSelectorList(raw: string): string[] {
  const list: string[] = [];
  let start = 0;
  let i = 0;
  let quote = 0;
  let parenDepth = 0;
  let bracketDepth = 0;

  while (i < raw.length) {
    const c = raw.charCodeAt(i);
    if (quote !== 0) {
      if (c === 92 /* \ */ && i + 1 < raw.length) {
        i += 2;
        continue;
      }
      if (c === quote) quote = 0;
      i++;
      continue;
    }
    if (c === 92 /* \ */ && i + 1 < raw.length) {
      i += 2;
      continue;
    }
    if (c === 34 || c === 39) {
      quote = c;
      i++;
      continue;
    }
    if (c === 40 /* ( */) {
      parenDepth++;
      i++;
      continue;
    }
    if (c === 41 /* ) */) {
      if (parenDepth > 0) parenDepth--;
      i++;
      continue;
    }
    if (c === 91 /* [ */) {
      bracketDepth++;
      i++;
      continue;
    }
    if (c === 93 /* ] */) {
      if (bracketDepth > 0) bracketDepth--;
      i++;
      continue;
    }
    if (c === 44 /* , */ && parenDepth === 0 && bracketDepth === 0) {
      const part = raw.slice(start, i).trim();
      if (part.length > 0) list.push(part);
      start = i + 1;
    }
    i++;
  }
  const tail = raw.slice(start).trim();
  if (tail.length > 0) list.push(tail);
  return list;
}

function readSelectorIdent(sel: string, start: number): { ident: string; next: number } {
  let i = start;
  const len = sel.length;
  while (i < len) {
    const c = sel.charCodeAt(i);
    if (isSimpleIdentCode(c)) {
      i++;
      continue;
    }
    if (c === 92 /* \ */ && i + 1 < len) {
      const nextCode = sel.charCodeAt(i + 1);
      if (isHexCode(nextCode)) {
        let hexEnd = i + 2;
        const maxHex = Math.min(len, i + 7);
        while (hexEnd < maxHex && isHexCode(sel.charCodeAt(hexEnd))) hexEnd++;
        if (hexEnd < len) {
          const ws = sel.charCodeAt(hexEnd);
          if (ws === 13 && hexEnd + 1 < len && sel.charCodeAt(hexEnd + 1) === 10) hexEnd += 2;
          else if (ws === 32 || ws === 9 || ws === 10 || ws === 13 || ws === 12) hexEnd += 1;
        }
        i = hexEnd;
      } else {
        i += 2;
      }
      continue;
    }
    break;
  }
  return { ident: unescapeCssIdent(sel.slice(start, i)), next: i };
}

function parseAttributeComponent(rawInside: string): SelectorAstComponent {
  const trimmed = rawInside.trim();
  let i = 0;
  const { ident: attrName, next } = readSelectorIdent(trimmed, 0);
  i = next;
  while (i < trimmed.length && trimmed.charCodeAt(i) <= 32) i++;
  if (i >= trimmed.length) {
    return { type: "attribute", name: attrName };
  }

  let operator = "equal";
  const opChar = trimmed.charCodeAt(i);
  if (opChar === 61 /* = */) {
    i++;
  } else if (
    (opChar === 126 /* ~ */ ||
      opChar === 124 /* | */ ||
      opChar === 94 /* ^ */ ||
      opChar === 36 /* $ */ ||
      opChar === 42) /* * */ &&
    i + 1 < trimmed.length &&
    trimmed.charCodeAt(i + 1) === 61 /* = */
  ) {
    operator = `${trimmed[i]!}=`;
    i += 2;
  } else {
    return {
      type: "attribute",
      name: attrName,
      operation: { operator: trimmed.slice(i), value: "" },
    };
  }

  while (i < trimmed.length && trimmed.charCodeAt(i) <= 32) i++;
  let rawVal = trimmed.slice(i);

  // Strip optional trailing `[iIsS]` case-sensitivity modifier outside quotes.
  if (rawVal.length > 0) {
    const q = rawVal.charCodeAt(0);
    if (q === 34 || q === 39) {
      let endQuote = 1;
      while (endQuote < rawVal.length) {
        const c = rawVal.charCodeAt(endQuote);
        if (c === 92 && endQuote + 1 < rawVal.length) {
          endQuote += 2;
          continue;
        }
        if (c === q) break;
        endQuote++;
      }
      rawVal = unescapeCssString(rawVal.slice(0, endQuote + 1));
    } else {
      const spaceIdx = rawVal.search(/\s+[iIsS]$/);
      if (spaceIdx !== -1) {
        rawVal = rawVal.slice(0, spaceIdx);
      }
      rawVal = unescapeCssIdent(rawVal.trim());
    }
  }

  return {
    type: "attribute",
    name: attrName,
    operation: { operator, value: rawVal },
  };
}

function parseSelectorComponents(rawSel: string): SelectorAstComponent[] {
  const sel = rawSel.trim();
  const components: SelectorAstComponent[] = [];
  let i = 0;
  let pendingSpace = false;

  while (i < sel.length) {
    const c = sel.charCodeAt(i);
    if (c <= 32) {
      pendingSpace = components.length > 0;
      i++;
      continue;
    }

    if (c === 62 /* > */ || c === 43 /* + */ || c === 126 /* ~ */) {
      pendingSpace = false;
      components.push({
        type: "combinator",
        value: c === 62 ? "child" : c === 43 ? "next-sibling" : "later-sibling",
      });
      i++;
      while (i < sel.length && sel.charCodeAt(i) <= 32) i++;
      continue;
    }

    if (pendingSpace) {
      components.push({ type: "combinator", value: "descendant" });
      pendingSpace = false;
    }

    if (c === 42 /* * */) {
      components.push({ type: "universal" });
      i++;
      continue;
    }

    if (c === 38 /* & */) {
      components.push({ type: "nesting" });
      i++;
      continue;
    }

    if (c === 46 /* . */) {
      const { ident, next } = readSelectorIdent(sel, i + 1);
      components.push({ type: "class", name: ident });
      i = next;
      continue;
    }

    if (c === 35 /* # */) {
      const { ident, next } = readSelectorIdent(sel, i + 1);
      components.push({ type: "id", name: ident });
      i = next;
      continue;
    }

    if (c === 91 /* [ */) {
      let j = i + 1;
      let quote = 0;
      while (j < sel.length) {
        const bc = sel.charCodeAt(j);
        if (quote !== 0) {
          if (bc === 92 && j + 1 < sel.length) {
            j += 2;
            continue;
          }
          if (bc === quote) quote = 0;
          j++;
          continue;
        }
        if (bc === 92 && j + 1 < sel.length) {
          j += 2;
          continue;
        }
        if (bc === 34 || bc === 39) {
          quote = bc;
          j++;
          continue;
        }
        if (bc === 93 /* ] */) break;
        j++;
      }
      components.push(parseAttributeComponent(sel.slice(i + 1, j)));
      i = j < sel.length ? j + 1 : sel.length;
      continue;
    }

    if (c === 58 /* : */) {
      if (i + 1 < sel.length && sel.charCodeAt(i + 1) === 58 /* :: */) {
        const { ident, next } = readSelectorIdent(sel, i + 2);
        let endIdx = next;
        if (endIdx < sel.length && sel.charCodeAt(endIdx) === 40 /* ( */) {
          let depth = 1;
          let quote = 0;
          endIdx++;
          while (endIdx < sel.length && depth > 0) {
            const pc = sel.charCodeAt(endIdx);
            if (quote !== 0) {
              if (pc === 92 && endIdx + 1 < sel.length) {
                endIdx += 2;
                continue;
              }
              if (pc === quote) quote = 0;
            } else if (pc === 34 || pc === 39) quote = pc;
            else if (pc === 40) depth++;
            else if (pc === 41) depth--;
            endIdx++;
          }
        }
        components.push({ type: "pseudo-element", kind: ident.toLowerCase() });
        i = endIdx;
        continue;
      }

      const { ident, next } = readSelectorIdent(sel, i + 1);
      const kind = ident.toLowerCase();
      if (next < sel.length && sel.charCodeAt(next) === 40 /* ( */) {
        let j = next + 1;
        let depth = 1;
        let quote = 0;
        while (j < sel.length && depth > 0) {
          const pc = sel.charCodeAt(j);
          if (quote !== 0) {
            if (pc === 92 && j + 1 < sel.length) {
              j += 2;
              continue;
            }
            if (pc === quote) quote = 0;
            j++;
            continue;
          }
          if (pc === 92 && j + 1 < sel.length) {
            j += 2;
            continue;
          }
          if (pc === 34 || pc === 39) {
            quote = pc;
            j++;
            continue;
          }
          if (pc === 40) depth++;
          else if (pc === 41) depth--;
          if (depth === 0) break;
          j++;
        }
        const innerRaw = sel.slice(next + 1, j);
        if (kind === "where" || kind === "is") {
          const innerList = splitTopLevelSelectorList(innerRaw).map(parseSelectorComponents);
          components.push({ type: "pseudo-class", kind, selectors: innerList });
        } else {
          components.push({ type: "pseudo-class", kind });
        }
        i = j < sel.length ? j + 1 : sel.length;
        continue;
      }

      components.push({ type: "pseudo-class", kind });
      i = next;
      continue;
    }

    const { ident, next } = readSelectorIdent(sel, i);
    if (next === i) {
      components.push({ type: sel[i]! });
      i++;
    } else {
      components.push({ type: "type", name: ident });
      i = next;
    }
  }

  return components;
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
        comp.operation.value.toLowerCase() === "false"
      );
    }
    if (
      (attrName === "data-theme" ||
        attrName === "data-mode" ||
        attrName === "data-color-scheme") &&
      comp.operation?.operator === "equal" &&
      comp.operation.value.toLowerCase() === "light"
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
        comp.operation.value.toLowerCase() === "false"
      );
    }
    if (
      (attrName === "data-theme" ||
        attrName === "data-mode" ||
        attrName === "data-color-scheme") &&
      comp.operation?.operator === "equal" &&
      comp.operation.value.toLowerCase() === "dark"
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
  sel: readonly SelectorAstComponent[],
  mediaDark: boolean,
): "light" | "dark" | null {
  if (sel.length === 0) return null;

  let sawRootAnchor = false;
  let sawLightMarker = false;
  let sawDarkMarker = false;

  for (let i = 0; i < sel.length; i++) {
    const comp = sel[i];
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

function isDarkVariantBranch(branch: readonly SelectorAstComponent[]): boolean {
  if (branch.length === 0) return false;
  if (classifyThemeScopeSelector(branch, false) === "dark") return true;

  // Match `.dark *`, `[data-draki-dark] *`, `:root.dark *`, `[data-theme="dark"] *`
  // emitted by `@custom-variant dark (&:where(.dark, .dark *));` or `(&:is(.dark *));`.
  if (branch.length >= 3) {
    const last = branch[branch.length - 1];
    const prev = branch[branch.length - 2];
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

function parseMediaQueryPrelude(
  rawPrelude: string,
  inheritedDark: boolean,
): { dark: boolean; unsupportedMedia?: string } {
  const queries = splitTopLevelSelectorList(rawPrelude);
  if (queries.length !== 1) {
    return { dark: inheritedDark, unsupportedMedia: "complex @media query" };
  }

  let q = queries[0]!.trim();
  const lower = q.toLowerCase();

  // Check optional media type / qualifier before `(`.
  const openParen = q.indexOf("(");
  if (openParen === -1) {
    return { dark: inheritedDark, unsupportedMedia: `@media ${q}` };
  }

  if (openParen > 0) {
    const prefix = lower.slice(0, openParen).trim();
    if (prefix === "all and" || prefix === "screen and") {
      q = q.slice(openParen).trim();
    } else {
      const mediaWord = prefix.replace(/\s+and$/, "").trim() || "media";
      return { dark: inheritedDark, unsupportedMedia: `@media ${mediaWord}` };
    }
  }

  if (!q.startsWith("(") || !q.endsWith(")")) {
    return { dark: inheritedDark, unsupportedMedia: "complex @media query" };
  }

  // Verify single top-level `(...)` group (not `(a) and (b)`).
  let depth = 0;
  for (let i = 0; i < q.length; i++) {
    const c = q.charCodeAt(i);
    if (c === 40) depth++;
    else if (c === 41) {
      depth--;
      if (depth === 0 && i < q.length - 1) {
        return { dark: inheritedDark, unsupportedMedia: "complex @media query" };
      }
    }
  }

  const inner = q.slice(1, -1).trim();
  const { ident: featureName, next } = readSelectorIdent(inner, 0);
  const featLower = featureName.toLowerCase();
  const rest = inner.slice(next).trim();

  if (rest.startsWith(":")) {
    const val = rest.slice(1).trim().toLowerCase();
    if (featLower === "hover" && val === "hover") {
      return { dark: inheritedDark };
    }
    if (featLower === "prefers-color-scheme" && val === "dark") {
      return { dark: true };
    }
  }

  return {
    dark: inheritedDark,
    unsupportedMedia: `@media (${featLower || "media"})`,
  };
}

function parseUtilitySelector(
  selectorComponents: readonly SelectorAstComponent[],
  mediaDark: boolean,
  unsupportedMedia?: string,
): { token: string; selector?: CssRuleSelector; error?: string } | null {
  if (selectorComponents.length === 0) return null;

  let components = selectorComponents;
  let token: string | undefined;
  let dark = mediaDark;
  let state: InteractionState | undefined;
  let dataAttr: string | undefined;
  let dataValue: string | undefined;
  let errorReason: string | undefined;

  // Support `@custom-variant dark (.dark &);` / `.dark .my-utility` ancestor dark prefixes.
  let firstCombIdx = -1;
  for (let i = 0; i < components.length; i++) {
    if (components[i]?.type === "combinator") {
      firstCombIdx = i;
      break;
    }
  }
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

  for (let i = 0; i < components.length; i++) {
    const comp = components[i]!;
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
        dataValue = comp.operation.value;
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

  if (!state && dataAttr === undefined) {
    return {
      token,
      selector: dark ? DARK_ONLY_SELECTOR : EMPTY_SELECTOR,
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
 * Single-pass, zero-FFI CSS stylesheet & selector scanner for compiled Tailwind CSS v4 output.
 * Extracts light/dark theme variables (`:root`, `.dark`, `@property`) and cascade-ordered
 * `CompiledStyleRule` entries indexed by token without N-API AST serialization overhead.
 */
export function parseCompiledTailwindCss(rawCss: string): ParsedTailwindCss {
  const themeVars = new Map<string, string>();
  const darkThemeVars = new Map<string, string>();
  const rulesByToken = new Map<string, Array<{ order: number; rule: CompiledStyleRule }>>();
  const errorsByToken = new Map<string, string>();
  let orderCounter = 0;

  const pushRule = (
    token: string,
    selector: CssRuleSelector,
    declarations: CssDeclaration[],
  ): void => {
    const existing = rulesByToken.get(token);
    const item = {
      order: orderCounter++,
      rule: { token, selector, declarations },
    };
    if (existing) {
      existing.push(item);
    } else {
      rulesByToken.set(token, [item]);
    }
  };

  const walkRange = (
    start: number,
    end: number,
    layerName: string | null,
    mediaDark: boolean,
    unsupportedMedia?: string,
  ): void => {
    let pos = start;

    while (pos < end) {
      pos = skipWsAndComments(rawCss, pos, end);
      if (pos >= end) break;

      // Scan rule header / at-rule prelude up to top-level `{` or `;`.
      let cursor = pos;
      let quote = 0;
      let parenDepth = 0;
      let bracketDepth = 0;
      let headerHasComment = false;
      let delimCode = 0;

      while (cursor < end) {
        const c = rawCss.charCodeAt(cursor);
        if (quote !== 0) {
          if (c === 92 /* \ */ && cursor + 1 < end) {
            cursor += 2;
            continue;
          }
          if (c === quote) quote = 0;
          cursor++;
          continue;
        }
        if (c === 92 /* \ */ && cursor + 1 < end) {
          cursor += 2;
          continue;
        }
        if (c === 34 || c === 39) {
          quote = c;
          cursor++;
          continue;
        }
        if (c === 47 && cursor + 1 < end && rawCss.charCodeAt(cursor + 1) === 42) {
          headerHasComment = true;
          const closeComment = rawCss.indexOf("*/", cursor + 2);
          if (closeComment === -1 || closeComment >= end) {
            cursor = end;
            break;
          }
          cursor = closeComment + 2;
          continue;
        }
        if (c === 40 /* ( */) {
          parenDepth++;
          cursor++;
          continue;
        }
        if (c === 41 /* ) */) {
          if (parenDepth > 0) parenDepth--;
          cursor++;
          continue;
        }
        if (c === 91 /* [ */) {
          bracketDepth++;
          cursor++;
          continue;
        }
        if (c === 93 /* ] */) {
          if (bracketDepth > 0) bracketDepth--;
          cursor++;
          continue;
        }
        if (parenDepth === 0 && bracketDepth === 0 && (c === 123 /* { */ || c === 59 /* ; */)) {
          delimCode = c;
          break;
        }
        cursor++;
      }

      if (delimCode === 59 /* ; */) {
        pos = cursor + 1;
        continue;
      }
      if (delimCode !== 123 /* { */) {
        break;
      }

      const openBrace = cursor;
      const closeBrace = findMatchingBrace(rawCss, openBrace, end);
      if (closeBrace === -1) break;

      if (rawCss.charCodeAt(pos) === 64 /* @ */) {
        const rawHeader = headerHasComment
          ? stripInlineComments(rawCss.slice(pos, openBrace)).trim()
          : rawCss.slice(pos, openBrace).trim();

        if (
          rawHeader.startsWith("@layer") &&
          (rawHeader.length === 6 || rawHeader.charCodeAt(6) <= 32)
        ) {
          const name = rawHeader.slice(6).trim().replace(/\s*\.\s*/g, ".");
          // Skip Tailwind's `@layer properties` browser-fallback reset block directly.
          if (name !== "properties") {
            walkRange(
              openBrace + 1,
              closeBrace,
              name.length > 0 ? name : layerName,
              mediaDark,
              unsupportedMedia,
            );
          }
        } else if (
          rawHeader.startsWith("@property") &&
          rawHeader.length > 9 &&
          rawHeader.charCodeAt(9) <= 32
        ) {
          const propName = rawHeader.slice(9).trim();
          if (propName.startsWith("--") && !themeVars.has(propName)) {
            const initVal = extractInitialValueFromPropertyBlock(
              rawCss,
              openBrace + 1,
              closeBrace,
            );
            if (initVal !== undefined) {
              themeVars.set(propName, initVal);
            }
          }
        } else if (
          rawHeader.startsWith("@media") &&
          (rawHeader.length === 6 || rawHeader.charCodeAt(6) <= 32 || rawHeader.charCodeAt(6) === 40)
        ) {
          const ctx = parseMediaQueryPrelude(rawHeader.slice(6).trim(), mediaDark);
          walkRange(
            openBrace + 1,
            closeBrace,
            layerName,
            ctx.dark,
            unsupportedMedia ?? ctx.unsupportedMedia,
          );
        } else if (
          rawHeader.startsWith("@supports") &&
          (rawHeader.length === 9 || rawHeader.charCodeAt(9) <= 32 || rawHeader.charCodeAt(9) === 40)
        ) {
          walkRange(openBrace + 1, closeBrace, layerName, mediaDark, unsupportedMedia);
        }

        pos = closeBrace + 1;
        continue;
      }

      // Fast path for plain single-class selectors (`.w-full`, `.p-4`, `.bg-\[\#123456\]`).
      if (!headerHasComment) {
        const simpleToken = tryParseSimpleClassSelector(rawCss, pos, openBrace);
        if (simpleToken !== null) {
          if (layerName !== "base" && layerName !== "theme") {
            if (unsupportedMedia) {
              if (!errorsByToken.has(simpleToken)) {
                errorsByToken.set(
                  simpleToken,
                  `Unsupported Tailwind variant/selector (${unsupportedMedia}) in class "${simpleToken}". ` +
                    `Supported variants: dark:, hover:, active:, disabled:, data-[...]:.`,
                );
              }
            } else {
              const decls = extractStyleRuleDeclarations(rawCss, openBrace + 1, closeBrace);
              pushRule(simpleToken, mediaDark ? DARK_ONLY_SELECTOR : EMPTY_SELECTOR, decls);
            }
          }
          pos = closeBrace + 1;
          continue;
        }
      }

      const selectorHeader = headerHasComment
        ? stripInlineComments(rawCss.slice(pos, openBrace))
        : rawCss.slice(pos, openBrace);
      const rawSelectors = splitTopLevelSelectorList(selectorHeader);

      let sawLightScope = false;
      let sawDarkScope = false;
      const utilitySelectors: SelectorAstComponent[][] = [];

      for (let s = 0; s < rawSelectors.length; s++) {
        const astSel = parseSelectorComponents(rawSelectors[s]!);
        const scope = classifyThemeScopeSelector(astSel, mediaDark);
        if (scope === "light") {
          sawLightScope = true;
        } else if (scope === "dark") {
          sawDarkScope = true;
        } else {
          utilitySelectors.push(astSel);
        }
      }

      let cachedDecls: CssDeclaration[] | undefined;
      const getDecls = (): CssDeclaration[] =>
        (cachedDecls ??= extractStyleRuleDeclarations(rawCss, openBrace + 1, closeBrace));

      if (!unsupportedMedia && (sawLightScope || sawDarkScope)) {
        const decls = getDecls();
        for (let dIdx = 0; dIdx < decls.length; dIdx++) {
          const d = decls[dIdx]!;
          if (!d.property.startsWith("--")) continue;
          if (sawLightScope) themeVars.set(d.property, d.value);
          if (sawDarkScope) darkThemeVars.set(d.property, d.value);
        }
      }

      if (utilitySelectors.length > 0 && layerName !== "base" && layerName !== "theme") {
        let decls: CssDeclaration[] | undefined;
        for (let u = 0; u < utilitySelectors.length; u++) {
          const parsedSel = parseUtilitySelector(
            utilitySelectors[u]!,
            mediaDark,
            unsupportedMedia,
          );
          if (!parsedSel) continue;
          if (parsedSel.error) {
            if (!errorsByToken.has(parsedSel.token)) {
              errorsByToken.set(parsedSel.token, parsedSel.error);
            }
            continue;
          }
          decls ??= getDecls();
          pushRule(parsedSel.token, parsedSel.selector!, decls);
        }
      }

      pos = closeBrace + 1;
    }
  };

  walkRange(0, rawCss.length, null, false, undefined);

  return { themeVars, darkThemeVars, rulesByToken, errorsByToken };
}
