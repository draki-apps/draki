import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  DRAKI_FRAGMENT_SYMBOL,
  DRAKI_HNODE_SYMBOL,
  type RawFragment,
  type RawHNode,
} from "../types.ts";

export function isRawHNode(value: unknown): value is RawHNode {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as Record<symbol, unknown>)[DRAKI_HNODE_SYMBOL] === true
  );
}

export function isRawFragment(value: unknown): value is RawFragment {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as Record<symbol, unknown>)[DRAKI_FRAGMENT_SYMBOL] === true
  );
}

export function isPromiseLike(value: unknown): boolean {
  return (
    (typeof value === "object" || typeof value === "function") &&
    value !== null &&
    typeof (value as { then?: unknown }).then === "function"
  );
}

export function describeInvalidValue(value: unknown): string {
  if (typeof value === "function") {
    const fnName = value.name ? ` (${value.name})` : "";
    return `JS function/closure${fnName}`;
  }
  if (typeof value === "object" && value !== null) {
    if ((value as Record<symbol, unknown>)[DRAKI_BINDING_SYMBOL] !== undefined) {
      return "symbolic binding";
    }
    if (isPromiseLike(value)) {
      return "Promise / async value";
    }
    const proto = Object.getPrototypeOf(value) as { constructor?: { name?: string } } | null;
    const ctor = proto?.constructor?.name;
    return ctor && ctor !== "Object" ? `class instance (${ctor})` : "plain object";
  }
  return typeof value;
}

const REGEX_PRECEDING_KEYWORDS = new Set([
  "return",
  "case",
  "throw",
  "in",
  "of",
  "typeof",
  "void",
  "delete",
  "yield",
  "await",
  "new",
  "else",
  "do",
  "instanceof",
]);

const REGEX_PRECEDING_PUNCT = new Set([
  "(",
  "[",
  "{",
  ",",
  ";",
  ":",
  "=",
  "!",
  "&",
  "|",
  "?",
  "+",
  "-",
  "*",
  "%",
  "^",
  "~",
]);

const STRING_PRECEDING_KEYWORDS = new Set([
  ...REGEX_PRECEDING_KEYWORDS,
  "from",
  "import",
  "export",
  "as",
  "extends",
]);

const THEME_ACTION_PROPS = new Set(["toggle", "setLight", "setDark", "setSystem", "set"]);

const COMPARISON_OPS = ["===", "!==", "==", "!=", "<=", ">=", "<", ">"] as const;

interface LexedSource {
  cleaned: string;
  stringLiterals: Map<number, string>;
}

/**
 * Single-pass lexer that strips comments, string literals, regex literals, and
 * template literal text chunks while preserving `${...}` interpolations intact.
 * Also records string literal payloads by cleaned offset for safe import parsing.
 */
function lexSourceForGuard(source: string): LexedSource {
  const len = source.length;
  const out: string[] = [];
  let outLen = 0;
  const stringLiterals = new Map<number, string>();
  const templateBraceStack: number[] = [];
  let canStartRegex = true;
  let prevWord = "";
  let i = 0;

  const emit = (chunk: string): void => {
    out.push(chunk);
    outLen += chunk.length;
  };

  const scanTemplateChunk = (): void => {
    while (i < len) {
      const c = source[i]!;
      if (c === "\\") {
        i += 2;
        continue;
      }
      if (c === "`") {
        i++;
        emit(" ");
        canStartRegex = false;
        prevWord = "";
        return;
      }
      if (c === "$" && source[i + 1] === "{") {
        i += 2;
        templateBraceStack.push(0);
        emit(" ${ ");
        canStartRegex = true;
        prevWord = "";
        return;
      }
      if (c === "\n") emit("\n");
      i++;
    }
  };

  while (i < len) {
    const ch = source[i]!;

    if (ch === "/" && source[i + 1] === "/") {
      i += 2;
      while (i < len && source[i] !== "\n") i++;
      emit(" ");
      prevWord = "";
      continue;
    }

    if (ch === "/" && source[i + 1] === "*") {
      i += 2;
      while (i < len && !(source[i] === "*" && source[i + 1] === "/")) {
        if (source[i] === "\n") emit("\n");
        i++;
      }
      i = Math.min(len, i + 2);
      emit(" ");
      prevWord = "";
      continue;
    }

    if (ch === '"' || ch === "'") {
      // Avoid starting a single-quoted string at a JSX contraction apostrophe (`It's {open ? 'a' : 'b'}`).
      if (
        ch === "'" &&
        i > 0 &&
        /[A-Za-z0-9]/.test(source[i - 1]!) &&
        !STRING_PRECEDING_KEYWORDS.has(prevWord)
      ) {
        emit(" ");
        i += 1;
        canStartRegex = false;
        prevWord = "";
        continue;
      }

      let j = i + 1;
      let closed = false;
      while (j < len) {
        const c = source[j]!;
        if (c === "\\") {
          if (source[j + 1] === "\r" && source[j + 2] === "\n") j += 3;
          else j += 2;
          continue;
        }
        if (c === ch) {
          closed = true;
          break;
        }
        if (c === "\n" || c === "\r") break;
        j++;
      }
      if (closed) {
        stringLiterals.set(outLen, source.slice(i + 1, j));
        emit(ch + ch);
        i = j + 1;
        canStartRegex = false;
      } else {
        // Lone unclosed quote (e.g. apostrophe in JSX text `<Text>Don't</Text>`).
        emit(" ");
        i += 1;
        canStartRegex = false;
      }
      prevWord = "";
      continue;
    }

    if (ch === "`") {
      i++;
      emit(" ");
      prevWord = "";
      scanTemplateChunk();
      continue;
    }

    if (ch === "/" && canStartRegex) {
      let j = i + 1;
      let inClass = false;
      let closed = false;
      while (j < len) {
        const c = source[j]!;
        if (c === "\\") {
          if (j + 1 >= len || source[j + 1] === "\n" || source[j + 1] === "\r") break;
          j += 2;
          continue;
        }
        if (c === "\n" || c === "\r") break;
        if (c === "[") inClass = true;
        else if (c === "]") inClass = false;
        else if (c === "/" && !inClass) {
          closed = true;
          break;
        }
        j++;
      }
      if (closed) {
        let k = j + 1;
        while (k < len && /[dgimsuvy]/.test(source[k]!)) k++;
        // Reject closing `/` followed by non-flag ident chars or `>` (e.g. `</Text>`, `</>`).
        if (k >= len || !/[A-Za-z0-9_$>]/.test(source[k]!)) {
          emit(" /_/ ");
          i = k;
          canStartRegex = false;
          prevWord = "";
          continue;
        }
      }
    }

    if (ch === "{") {
      if (templateBraceStack.length > 0) {
        templateBraceStack[templateBraceStack.length - 1]! += 1;
      }
      emit("{");
      i++;
      canStartRegex = true;
      prevWord = "";
      continue;
    }
    if (ch === "}") {
      if (templateBraceStack.length > 0) {
        const depth = templateBraceStack[templateBraceStack.length - 1]!;
        if (depth === 0) {
          templateBraceStack.pop();
          emit(" } ");
          i++;
          prevWord = "";
          scanTemplateChunk();
          continue;
        }
        templateBraceStack[templateBraceStack.length - 1] = depth - 1;
      }
      emit("}");
      i++;
      canStartRegex = false;
      prevWord = "";
      continue;
    }

    if (/[A-Za-z_$]/.test(ch)) {
      let j = i + 1;
      while (j < len && /[\w$]/.test(source[j]!)) j++;
      const word = source.slice(i, j);
      emit(word);
      canStartRegex = REGEX_PRECEDING_KEYWORDS.has(word);
      prevWord = word;
      i = j;
      continue;
    }

    if (/[0-9]/.test(ch)) {
      let j = i + 1;
      while (j < len && /[0-9A-Za-z_.]/.test(source[j]!)) j++;
      emit(source.slice(i, j));
      canStartRegex = false;
      prevWord = "";
      i = j;
      continue;
    }

    if (/\s/.test(ch)) {
      emit(ch);
      prevWord = "";
      i++;
      continue;
    }

    // Handle postfix/prefix `++` and `--` before single-char `+`/`-` so `x++ / 2` stays division.
    if ((ch === "+" && source[i + 1] === "+") || (ch === "-" && source[i + 1] === "-")) {
      emit(ch + ch);
      canStartRegex = false;
      prevWord = "";
      i += 2;
      continue;
    }

    emit(ch);
    if (ch === ")" || ch === "]" || ch === "<" || ch === ">") {
      canStartRegex = false;
    } else if (REGEX_PRECEDING_PUNCT.has(ch) || ch === "/") {
      canStartRegex = true;
    }
    prevWord = "";
    i++;
  }

  return { cleaned: out.join(""), stringLiterals };
}

function isAllTypeNamedClause(clause: string): boolean {
  const braceMatch = /^\s*\{([^}]*)\}\s*(?:from\s*)?$/.exec(clause);
  if (!braceMatch) return false;
  const parts = braceMatch[1]!
    .split(",")
    .map((p) => p.trim())
    .filter(Boolean);
  return parts.length > 0 && parts.every((p) => /^type\s+/.test(p));
}

interface ParsedModuleImports {
  relativeSpecifiers: string[];
  genModelAliases: string[];
  genNamespaceAliases: string[];
}

function parseModuleImports(lexed: LexedSource): ParsedModuleImports {
  const relativeSpecifiers: string[] = [];
  const genModelAliases: string[] = [];
  const genNamespaceAliases: string[] = [];
  const seenRel = new Set<string>();

  const recordRelative = (specifier: string): void => {
    if (
      specifier.startsWith("./") ||
      specifier.startsWith("../") ||
      specifier === "." ||
      specifier === ".."
    ) {
      if (!seenRel.has(specifier)) {
        seenRel.add(specifier);
        relativeSpecifiers.push(specifier);
      }
    }
  };

  const importRe = /(?<![.$\w])import\s+([^;"'`()]*?)(["'])\2/g;
  let m: RegExpExecArray | null;
  while ((m = importRe.exec(lexed.cleaned)) !== null) {
    const clause = m[1]!;
    const trimmedClause = clause.trim();
    const isSideEffect = trimmedClause.length === 0;
    if (!isSideEffect && !/\bfrom$/.test(trimmedClause)) continue;
    // Reject `import type { ... }`, `import type * as ...`, `import type Foo` (including after comments).
    if (!isSideEffect && /^type(?:\s*(?:\{|\*)|\s+(?!from\b))/.test(trimmedClause)) continue;
    if (!isSideEffect && isAllTypeNamedClause(trimmedClause)) continue;

    const quoteOffset = m.index + m[0].length - 2;
    const specifier = lexed.stringLiterals.get(quoteOffset);
    if (!specifier) continue;

    recordRelative(specifier);

    if (/\.draki\/[^/]*\.gen(?:\.[cm]?[jt]s)?$/i.test(specifier.replace(/\\/g, "/"))) {
      const namedMatch = /\{([^}]*)\}/.exec(trimmedClause);
      if (namedMatch) {
        for (const rawItem of namedMatch[1]!.split(",")) {
          const item = rawItem.trim();
          if (!item || /^type\s+/.test(item)) continue;
          const modelSpec = /^model(?:\s+as\s+([A-Za-z_$][\w$]*))?$/.exec(item);
          if (modelSpec) {
            genModelAliases.push(modelSpec[1] ?? "model");
          }
        }
      }
      const nsMatch = /\*\s+as\s+([A-Za-z_$][\w$]*)/.exec(trimmedClause);
      if (nsMatch) {
        genNamespaceAliases.push(nsMatch[1]!);
      }
    }
  }

  const exportFromRe =
    /(?<![.$\w])export\s+((?:type\s+)?(?:\*(?:\s+as\s+[A-Za-z_$][\w$]*)?|\{[^}]*\}))\s*from\s*(["'])\2/g;
  while ((m = exportFromRe.exec(lexed.cleaned)) !== null) {
    const trimmedClause = m[1]!.trim();
    if (/^type\b/.test(trimmedClause) || isAllTypeNamedClause(trimmedClause)) continue;
    const quoteOffset = m.index + m[0].length - 2;
    const specifier = lexed.stringLiterals.get(quoteOffset);
    if (!specifier) continue;
    recordRelative(specifier);
  }

  return { relativeSpecifiers, genModelAliases, genNamespaceAliases };
}

/**
 * Extracts runtime relative module import/re-export specifiers (`./...`, `../...`)
 * from a TS/TSX file, ignoring comments, string literals, and `import type`/`export type`.
 */
export function extractRelativeImportSpecifiers(sourceCode: string): string[] {
  return parseModuleImports(lexSourceForGuard(sourceCode)).relativeSpecifiers;
}

function collectDynamicHookIdentifiers(
  cleaned: string,
  explicitDynamicIdents: Set<string>,
): void {
  // const [x, setX] = useUiState(...)
  const uiStateRe =
    /(?<![.$\w])(?:const|let|var)\s*\[\s*([A-Za-z_$][\w$]*)(?:\s*,[^\]]*)?\]\s*(?::[^=]+)?=\s*useUiState\b(?=\s*[<(])/g;
  let m: RegExpExecArray | null;
  while ((m = uiStateRe.exec(cleaned)) !== null) {
    explicitDynamicIdents.add(m[1]!);
  }

  // const x = useTheme() / useRoute() / useSearchParams() / useParams() / usePathname()
  const hookVarRe =
    /(?<![.$\w])(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*(?::[^=]+)?=\s*(?:useTheme|useRoute|useSearchParams|useParams|usePathname)\b(?=\s*[<(])/g;
  while ((m = hookVarRe.exec(cleaned)) !== null) {
    explicitDynamicIdents.add(m[1]!);
  }

  // const { a, b: alias } = useTheme() / useRoute() / useSearchParams() / useParams()
  const hookDestructRe =
    /(?<![.$\w])(?:const|let|var)\s*\{([^}]*)\}\s*(?::[^=]+)?=\s*(useTheme|useRoute|useSearchParams|useParams)\b(?=\s*[<(])/g;
  while ((m = hookDestructRe.exec(cleaned)) !== null) {
    const rawBody = m[1]!;
    const hookName = m[2]!;
    for (const rawPart of rawBody.split(",")) {
      const part = rawPart.trim();
      if (!part || part.startsWith("...")) continue;
      const withoutDefault = part.split("=")[0]!.trim();
      const aliasMatch = /^([A-Za-z_$][\w$]*)\s*:\s*([A-Za-z_$][\w$]*)$/.exec(withoutDefault);
      if (aliasMatch) {
        const propName = aliasMatch[1]!;
        const localName = aliasMatch[2]!;
        if (hookName === "useTheme" && THEME_ACTION_PROPS.has(propName)) continue;
        explicitDynamicIdents.add(localName);
      } else if (/^[A-Za-z_$][\w$]*$/.test(withoutDefault)) {
        if (hookName === "useTheme" && THEME_ACTION_PROPS.has(withoutDefault)) continue;
        explicitDynamicIdents.add(withoutDefault);
      }
    }
  }
}

function skipWhitespace(s: string, idx: number): number {
  let i = idx;
  while (i < s.length && /\s/.test(s[i]!)) i++;
  return i;
}

function prevNonWhitespaceIndex(s: string, idx: number): number {
  let i = idx - 1;
  while (i >= 0 && /\s/.test(s[i]!)) i--;
  return i;
}

function findMatchingBracket(
  s: string,
  openIdx: number,
  openCh: string,
  closeCh: string,
): number {
  let depth = 0;
  for (let i = openIdx; i < s.length; i++) {
    const c = s[i]!;
    if (c === openCh) depth++;
    else if (c === closeCh) {
      depth--;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function scanMemberCallChain(
  s: string,
  startAfterIdent: number,
): { end: number; hasMember: boolean } {
  let pos = startAfterIdent;
  let hasMember = false;

  while (pos < s.length) {
    const next = skipWhitespace(s, pos);
    if (next >= s.length) break;

    if (s[next] === "." || (s[next] === "?" && s[next + 1] === ".")) {
      const afterDot = skipWhitespace(s, s[next] === "?" ? next + 2 : next + 1);
      const idMatch = /^[A-Za-z_$][\w$]*/.exec(s.slice(afterDot));
      if (!idMatch) break;
      pos = afterDot + idMatch[0].length;
      hasMember = true;
      continue;
    }

    if (s[next] === "(") {
      const closeIdx = findMatchingBracket(s, next, "(", ")");
      if (closeIdx === -1) break;
      pos = closeIdx + 1;
      continue;
    }

    if (s[next] === "[") {
      const closeIdx = findMatchingBracket(s, next, "[", "]");
      if (closeIdx === -1) break;
      pos = closeIdx + 1;
      hasMember = true;
      continue;
    }

    if (s[next] === "!" && s[next + 1] !== "=") {
      pos = next + 1;
      continue;
    }

    break;
  }

  return { end: pos, hasMember };
}

function hasTernaryColonAhead(s: string, afterQ: number): boolean {
  if (afterQ >= s.length) return false;
  const first = s[afterQ]!;
  if (
    first === "." ||
    first === ":" ||
    first === "?" ||
    first === ")" ||
    first === "]" ||
    first === "}" ||
    first === "," ||
    first === ";" ||
    s.startsWith("</", afterQ)
  ) {
    return false;
  }

  let parenDepth = 0;
  let bracketDepth = 0;
  let braceDepth = 0;

  for (let i = afterQ; i < s.length; i++) {
    const c = s[i]!;
    if (c === "(") {
      parenDepth++;
    } else if (c === ")") {
      if (parenDepth === 0) return false;
      parenDepth--;
    } else if (c === "[") {
      bracketDepth++;
    } else if (c === "]") {
      if (bracketDepth === 0) return false;
      bracketDepth--;
    } else if (c === "{") {
      braceDepth++;
    } else if (c === "}") {
      if (braceDepth === 0) return false;
      braceDepth--;
    } else if (parenDepth === 0 && bracketDepth === 0 && braceDepth === 0) {
      if (c === ";") return false;
      if (c === ":") return true;
    }
  }
  return false;
}

function isPrecededByValueToken(s: string, prevIdx: number): boolean {
  if (prevIdx < 0) return false;
  const ch = s[prevIdx]!;
  if (ch === ")" || ch === "]") return true;
  if (!/[\w$]/.test(ch)) return false;
  let wStart = prevIdx;
  while (wStart > 0 && /[\w$]/.test(s[wStart - 1]!)) wStart--;
  return !REGEX_PRECEDING_KEYWORDS.has(s.slice(wStart, prevIdx + 1));
}

function isUnaryBangAt(s: string, bangIdx: number): boolean {
  if (bangIdx < 0 || s[bangIdx] !== "!") return false;
  if (s[bangIdx + 1] === "=") return false;
  // Reject postfix TS non-null assertions (`fn()!`, `foo!`) and JSX punctuation (`Hello! open`).
  return !isPrecededByValueToken(s, bangIdx - 1);
}

function skipSimpleComparisonRhs(s: string, start: number): number | null {
  const pos = skipWhitespace(s, start);
  if (pos >= s.length) return null;
  if ((s[pos] === '"' && s[pos + 1] === '"') || (s[pos] === "'" && s[pos + 1] === "'")) {
    return pos + 2;
  }
  const numMatch = /^[+-]?(?:\d+\.?\d*|\.\d+)/.exec(s.slice(pos));
  if (numMatch) return pos + numMatch[0].length;
  const idMatch = /^[A-Za-z_$][\w$]*/.exec(s.slice(pos));
  if (idMatch) {
    return scanMemberCallChain(s, pos + idMatch[0].length).end;
  }
  return null;
}

function containsDynamicTarget(
  expr: string,
  explicitDynamicIdents: ReadonlySet<string>,
  ambientRootIdents: ReadonlySet<string>,
): boolean {
  const idRe = /[A-Za-z_$][\w$]*/g;
  let m: RegExpExecArray | null;
  while ((m = idRe.exec(expr)) !== null) {
    const ident = m[0]!;
    const start = m.index;
    const prevIdx = prevNonWhitespaceIndex(expr, start);
    if (prevIdx >= 0 && expr[prevIdx] === ".") continue;

    if (explicitDynamicIdents.has(ident)) return true;
    if (ambientRootIdents.has(ident)) {
      const { hasMember } = scanMemberCallChain(expr, start + ident.length);
      if (hasMember) return true;
    }
  }
  return false;
}

/**
 * Static guard catching JS truthiness branching on symbolic state, model,
 * params, hook bindings (`useUiState`, `useTheme`, `useRoute`, `useSearchParams`,
 * `useParams`, `usePathname`), and aliased `.draki/*.gen` model imports,
 * which Proxy/object traps alone cannot intercept because every object is truthy in JS.
 */
export function assertNoDynamicStateBranching(
  sourceCode: string,
  filePath: string,
): void {
  const lexed = lexSourceForGuard(sourceCode);
  const { cleaned } = lexed;
  const { genModelAliases, genNamespaceAliases } = parseModuleImports(lexed);

  const explicitDynamicIdents = new Set<string>(genModelAliases);
  collectDynamicHookIdentifiers(cleaned, explicitDynamicIdents);

  const ambientRootIdents = new Set<string>([
    "state",
    "model",
    "params",
    ...genNamespaceAliases,
  ]);

  // 1. Check `if (...)` conditions using balanced parentheses.
  const ifRe = /(?<![.$\w])if\s*\(/g;
  let m: RegExpExecArray | null;
  while ((m = ifRe.exec(cleaned)) !== null) {
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingBracket(cleaned, openIdx, "(", ")");
    if (closeIdx === -1) continue;
    const cond = cleaned.slice(openIdx + 1, closeIdx);
    if (containsDynamicTarget(cond, explicitDynamicIdents, ambientRootIdents)) {
      throw new StaticEvalError(
        `Static guard violation in ${filePath}: detected JS 'if' statement branching on symbolic state/model/params ("if (${cond.trim()})"). ` +
          `Use .branch(whenTrue, whenFalse) or <Show when={...}> instead.`,
      );
    }
  }

  // 2. Check parenthesized negation `!(...)`.
  const parenBangRe = /!\s*\(/g;
  while ((m = parenBangRe.exec(cleaned)) !== null) {
    if (!isUnaryBangAt(cleaned, m.index)) continue;
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingBracket(cleaned, openIdx, "(", ")");
    if (closeIdx === -1) continue;
    const inner = cleaned.slice(openIdx + 1, closeIdx);
    if (containsDynamicTarget(inner, explicitDynamicIdents, ambientRootIdents)) {
      throw new StaticEvalError(
        `Static guard violation in ${filePath}: detected JS boolean negation on symbolic state/model/params ("!(${inner.trim()})"). ` +
          `Use .not() or <Show> instead.`,
      );
    }
  }

  // 3. Check direct negation (`!x`), ternary (`x ? ...`), and logical (`x &&`, `x ||`)
  //    on all guarded identifiers and their member/call chains (including inside `${...}`).
  const idRe = /[A-Za-z_$][\w$]*/g;
  while ((m = idRe.exec(cleaned)) !== null) {
    const ident = m[0]!;
    const start = m.index;
    const end = start + ident.length;

    const isExplicit = explicitDynamicIdents.has(ident);
    const isAmbient = ambientRootIdents.has(ident);
    if (!isExplicit && !isAmbient) continue;

    // Ignore property accesses like `props.open` or `foo.model`.
    const prevIdx = prevNonWhitespaceIndex(cleaned, start);
    if (prevIdx >= 0 && cleaned[prevIdx] === ".") continue;

    const { end: chainEnd, hasMember } = scanMemberCallChain(cleaned, end);
    const eligibleForStrictChecks = isExplicit || hasMember;
    const baseSnippet = cleaned.slice(start, chainEnd).trim();

    if (eligibleForStrictChecks && prevIdx >= 0 && isUnaryBangAt(cleaned, prevIdx)) {
      throw new StaticEvalError(
        `Static guard violation in ${filePath}: detected JS boolean negation on symbolic state/model/params ("!${baseSnippet}"). ` +
          `Use .not() or <Show> instead.`,
      );
    }

    let branchPos = skipWhitespace(cleaned, chainEnd);
    let branchSnippet = baseSnippet;

    if (eligibleForStrictChecks) {
      for (const cmpOp of COMPARISON_OPS) {
        if (cleaned.startsWith(cmpOp, branchPos)) {
          const rhsEnd = skipSimpleComparisonRhs(cleaned, branchPos + cmpOp.length);
          if (rhsEnd !== null) {
            branchSnippet = cleaned.slice(start, rhsEnd).trim();
            branchPos = skipWhitespace(cleaned, rhsEnd);
          }
          break;
        }
      }
    }

    // Unwrap redundant grouping parens like `return (open) ? a : b` without matching calls `fn(open) ?`.
    let outerStart = start;
    while (cleaned[branchPos] === ")") {
      const before = prevNonWhitespaceIndex(cleaned, outerStart);
      if (before < 0 || cleaned[before] !== "(") break;
      if (isPrecededByValueToken(cleaned, prevNonWhitespaceIndex(cleaned, before))) break;
      outerStart = before;
      branchPos = skipWhitespace(cleaned, branchPos + 1);
    }

    if (eligibleForStrictChecks && cleaned[branchPos] === "?") {
      const afterQ = skipWhitespace(cleaned, branchPos + 1);
      if (hasTernaryColonAhead(cleaned, afterQ)) {
        throw new StaticEvalError(
          `Static guard violation in ${filePath}: detected JS ternary expression on symbolic state/model/params ("${branchSnippet} ?"). ` +
            `Use .branch(whenTrue, whenFalse) or <Show when={...} fallback={...}> instead.`,
        );
      }
    }

    if (cleaned.startsWith("&&", branchPos) || cleaned.startsWith("||", branchPos)) {
      const op = cleaned.slice(branchPos, branchPos + 2);
      throw new StaticEvalError(
        `Static guard violation in ${filePath}: detected JS logical branching on symbolic state/model/params ("${branchSnippet} ${op}"). ` +
          `Use .and()/.or()/.branch() or <Show when={...}> instead.`,
      );
    }
  }
}
