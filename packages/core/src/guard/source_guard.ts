import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  DRAKI_COMPONENT_SYMBOL,
  DRAKI_FRAGMENT_SYMBOL,
  DRAKI_HNODE_SYMBOL,
  type RawComponentNode,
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

export function isRawComponentNode(value: unknown): value is RawComponentNode {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as Record<symbol, unknown>)[DRAKI_COMPONENT_SYMBOL] === true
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
  if (typeof value === "number" && !Number.isFinite(value)) {
    return `non-finite number (${String(value)})`;
  }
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

const DYNAMIC_TRIGGER_FAST_PATH_RE =
  /(?:\b(?:state|model|params|useUiState|useTheme|useRoute|useSearchParams|useParams|usePathname|BoolInput|BoolExpr|StrExpr|NumExpr|ListExpr|OptionExpr|StructStateProxy|UiStateExpr|SymbolicRoute|SymbolicTheme|SymbolicParams|SymbolicSearchParams)\b|\.draki[/\\]|<For\b|\.each\b)/;

const STRICT_DYNAMIC_PROP_TYPE_RE =
  /\b(?:BoolInput|BoolExpr|StrExpr|NumExpr|ListExpr|OptionExpr|StructStateProxy|UiStateExpr|SymbolicRoute|SymbolicTheme|SymbolicParams|SymbolicSearchParams)\b/;

const IDENT_STICKY_RE = /[A-Za-z_$][\w$]*/y;
const NUM_STICKY_RE = /[+-]?(?:\d+\.?\d*|\.\d+)/y;

const MODULE_IMPORT_RE = /(?<![.$\w])import\s+([^;"'`()]*?)(["'])\2/g;
const MODULE_EXPORT_FROM_RE =
  /(?<![.$\w])export\s+((?:type\s+)?(?:\*(?:\s+as\s+[A-Za-z_$][\w$]*)?|\{[^}]*\}))\s*from\s*(["'])\2/g;
const HOOK_DECL_RE = /(?<![.$\w])(?:const|let|var)\s*/g;
const ALIAS_DECL_RE = /(?<![.$\w])(?:const|let|var)\s+([A-Za-z_$][\w$]*)/g;
const FOR_TAG_RE = /<For\b/g;
const EACH_CALL_RE = /\.each\s*\(/g;
const FUNCTION_KW_RE = /(?<![.$\w])function\b/g;
const IFACE_DECL_RE = /(?<![.$\w])(?:interface|type)\s+([A-Za-z_$][\w$]*)\s*(?:<[^>]*>\s*)?(?:=\s*)?\{/g;
const IF_STMT_RE = /(?<![.$\w])if\s*\(/g;
const SWITCH_STMT_RE = /(?<![.\w$])switch\s*\(/g;
const BOOLEAN_CALL_RE = /(?<![.\w$])Boolean\s*\(/g;
const PAREN_BANG_RE = /!\s*\(/g;

const CANDIDATE_REGEX_CACHE = new Map<string, RegExp>();

function buildCandidateIdentRegex(
  explicitDynamicIdents: ReadonlySet<string>,
  ambientRootIdents: ReadonlySet<string>,
  allDynamicScopeIdents: ReadonlySet<string>,
): RegExp | null {
  const names: string[] = [];
  const seen = new Set<string>();
  for (const set of [explicitDynamicIdents, ambientRootIdents, allDynamicScopeIdents]) {
    for (const id of set) {
      if (!seen.has(id)) {
        seen.add(id);
        names.push(id);
      }
    }
  }
  if (names.length === 0) return null;
  names.sort((a, b) => b.length - a.length || (a < b ? -1 : a > b ? 1 : 0));
  const key = names.join("|");
  let cached = CANDIDATE_REGEX_CACHE.get(key);
  if (!cached) {
    const pattern = `(?<![$\\w])(?:${names.map((n) => n.replace(/\$/g, "\\$")).join("|")})(?![$\\w])`;
    cached = new RegExp(pattern, "g");
    if (CANDIDATE_REGEX_CACHE.size >= 512) CANDIDATE_REGEX_CACHE.clear();
    CANDIDATE_REGEX_CACHE.set(key, cached);
  }
  cached.lastIndex = 0;
  return cached;
}

function matchSticky(re: RegExp, s: string, pos: number): RegExpExecArray | null {
  re.lastIndex = pos;
  return re.exec(s);
}

function isWsAt(s: string, i: number): boolean {
  const c = s.charCodeAt(i);
  if (c <= 32) return c === 32 || c === 9 || c === 10 || c === 13 || c === 12 || c === 11;
  return c >= 128 && /\s/.test(s[i]!);
}

function isIdentStartCode(c: number): boolean {
  return (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || c === 95 || c === 36;
}

function isIdentPartCode(c: number): boolean {
  return (
    (c >= 65 && c <= 90) ||
    (c >= 97 && c <= 122) ||
    (c >= 48 && c <= 57) ||
    c === 95 ||
    c === 36
  );
}

function isDigitCode(c: number): boolean {
  return c >= 48 && c <= 57;
}

function isAlnumCode(c: number): boolean {
  return (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || (c >= 48 && c <= 57);
}

function isRegexFlagCode(c: number): boolean {
  return (
    c === 100 || // d
    c === 103 || // g
    c === 105 || // i
    c === 109 || // m
    c === 115 || // s
    c === 117 || // u
    c === 118 || // v
    c === 121 // y
  );
}

function isNumTailCode(c: number): boolean {
  return isAlnumCode(c) || c === 95 || c === 46; // _ or .
}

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
        isAlnumCode(source.charCodeAt(i - 1)) &&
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
        while (k < len && isRegexFlagCode(source.charCodeAt(k))) k++;
        // Reject closing `/` followed by non-flag ident chars or `>` (e.g. `</Text>`, `</>`).
        const nextCode = k < len ? source.charCodeAt(k) : 0;
        if (k >= len || (!isIdentPartCode(nextCode) && nextCode !== 62 /* > */)) {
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

    const code = source.charCodeAt(i);
    if (isIdentStartCode(code)) {
      let j = i + 1;
      while (j < len && isIdentPartCode(source.charCodeAt(j))) j++;
      const word = source.slice(i, j);
      emit(word);
      canStartRegex = REGEX_PRECEDING_KEYWORDS.has(word);
      prevWord = word;
      i = j;
      continue;
    }

    if (isDigitCode(code)) {
      let j = i + 1;
      while (j < len && isNumTailCode(source.charCodeAt(j))) j++;
      emit(source.slice(i, j));
      canStartRegex = false;
      prevWord = "";
      i = j;
      continue;
    }

    if (isWsAt(source, i)) {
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
  if (lexed.stringLiterals.size === 0) {
    return { relativeSpecifiers, genModelAliases, genNamespaceAliases };
  }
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

  MODULE_IMPORT_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = MODULE_IMPORT_RE.exec(lexed.cleaned)) !== null) {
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

  MODULE_EXPORT_FROM_RE.lastIndex = 0;
  while ((m = MODULE_EXPORT_FROM_RE.exec(lexed.cleaned)) !== null) {
    const trimmedClause = m[1]!.trim();
    if (/^type\b/.test(trimmedClause) || isAllTypeNamedClause(trimmedClause)) continue;
    const quoteOffset = m.index + m[0].length - 2;
    const specifier = lexed.stringLiterals.get(quoteOffset);
    if (!specifier) continue;
    recordRelative(specifier);
  }

  return { relativeSpecifiers, genModelAliases, genNamespaceAliases };
}

function findInitializerEq(s: string, startIdx: number): number {
  let parenDepth = 0;
  let bracketDepth = 0;
  let braceDepth = 0;
  let angleDepth = 0;
  for (let i = startIdx; i < s.length; i++) {
    const ch = s[i]!;
    if (ch === "(") parenDepth++;
    else if (ch === ")") {
      if (parenDepth === 0) return -1;
      parenDepth--;
    } else if (ch === "[") bracketDepth++;
    else if (ch === "]") {
      if (bracketDepth === 0) return -1;
      bracketDepth--;
    } else if (ch === "{") braceDepth++;
    else if (ch === "}") {
      if (braceDepth === 0) return -1;
      braceDepth--;
    } else if (parenDepth === 0 && bracketDepth === 0 && braceDepth === 0) {
      if (ch === "<") angleDepth++;
      else if (ch === ">" && angleDepth > 0 && s[i - 1] !== "=" && s[i - 1] !== "-") angleDepth--;
      else if (angleDepth === 0 && ch === "=") {
        const next = s[i + 1];
        if (next === "=" || next === ">") continue;
        return i;
      } else if (angleDepth === 0 && (ch === ";" || ch === "\n")) {
        return -1;
      }
    }
  }
  return -1;
}

function readSimpleRhsEnd(s: string, startIdx: number): number {
  let parenDepth = 0;
  let bracketDepth = 0;
  let braceDepth = 0;
  let seenNonWs = false;
  for (let i = startIdx; i < s.length; i++) {
    const ch = s[i]!;
    if (ch === "(") {
      seenNonWs = true;
      parenDepth++;
    } else if (ch === ")") {
      if (parenDepth === 0) return i;
      parenDepth--;
    } else if (ch === "[") {
      seenNonWs = true;
      bracketDepth++;
    } else if (ch === "]") {
      if (bracketDepth === 0) return i;
      bracketDepth--;
    } else if (ch === "{") {
      seenNonWs = true;
      braceDepth++;
    } else if (ch === "}") {
      if (braceDepth === 0) return i;
      braceDepth--;
    } else if (parenDepth === 0 && bracketDepth === 0 && braceDepth === 0) {
      if (ch === ";" || ch === ",") return i;
      if (ch === "\n") {
        if (!seenNonWs) continue;
        const nextPos = skipWhitespace(s, i + 1);
        if (s[nextPos] === "." || (s[nextPos] === "?" && s[nextPos + 1] === ".")) {
          continue;
        }
        return i;
      }
      if (!/\s/.test(ch)) seenNonWs = true;
    } else if (!/\s/.test(ch)) {
      seenNonWs = true;
    }
  }
  return s.length;
}

function isHookCallAt(s: string, idx: number, names: readonly string[]): boolean {
  for (const name of names) {
    if (!s.startsWith(name, idx)) continue;
    const afterName = idx + name.length;
    if (afterName < s.length && /[\w$]/.test(s[afterName]!)) continue;
    const next = skipWhitespace(s, afterName);
    return s[next] === "(" || s[next] === "<";
  }
  return false;
}

const HOOK_TRIGGER_RE = /\buse(?:UiState|Theme|Route|SearchParams|Params|Pathname)\b/;

function collectDynamicHookIdentifiers(
  cleaned: string,
  explicitDynamicIdents: Set<string>,
): void {
  if (!HOOK_TRIGGER_RE.test(cleaned)) return;
  HOOK_DECL_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = HOOK_DECL_RE.exec(cleaned)) !== null) {
    let pos = skipWhitespace(cleaned, m.index + m[0].length);
    if (cleaned[pos] === "[") {
      const close = findMatchingBracket(cleaned, pos, "[", "]");
      if (close === -1) continue;
      const first = /^\s*([A-Za-z_$][\w$]*)/.exec(cleaned.slice(pos + 1, close));
      const eq = findInitializerEq(cleaned, close + 1);
      if (first && eq !== -1) {
        const rhs = skipWhitespace(cleaned, eq + 1);
        if (isHookCallAt(cleaned, rhs, ["useUiState"])) explicitDynamicIdents.add(first[1]!);
      }
      HOOK_DECL_RE.lastIndex = close + 1;
      continue;
    }
    if (cleaned[pos] === "{") {
      const close = findMatchingBracket(cleaned, pos, "{", "}");
      if (close === -1) continue;
      const eq = findInitializerEq(cleaned, close + 1);
      if (eq !== -1) {
        const rhs = skipWhitespace(cleaned, eq + 1);
        const hookNames = ["useTheme", "useRoute", "useSearchParams", "useParams"] as const;
        const matched = hookNames.find((name) => isHookCallAt(cleaned, rhs, [name]));
        if (matched) {
          const rawBody = cleaned.slice(pos + 1, close);
          for (const rawPart of rawBody.split(",")) {
            const part = rawPart.trim();
            if (!part || part.startsWith("...")) continue;
            const withoutDefault = part.split("=")[0]!.trim();
            const aliasMatch = /^([A-Za-z_$][\w$]*)\s*:\s*([A-Za-z_$][\w$]*)$/.exec(withoutDefault);
            if (aliasMatch) {
              const propName = aliasMatch[1]!;
              const localName = aliasMatch[2]!;
              if (matched === "useTheme" && THEME_ACTION_PROPS.has(propName)) continue;
              explicitDynamicIdents.add(localName);
            } else if (/^[A-Za-z_$][\w$]*$/.test(withoutDefault)) {
              if (matched === "useTheme" && THEME_ACTION_PROPS.has(withoutDefault)) continue;
              explicitDynamicIdents.add(withoutDefault);
            }
          }
        }
      }
      HOOK_DECL_RE.lastIndex = close + 1;
      continue;
    }
    const idMatch = matchSticky(IDENT_STICKY_RE, cleaned, pos);
    if (!idMatch) continue;
    const eq = findInitializerEq(cleaned, pos + idMatch[0].length);
    if (eq === -1) continue;
    const rhs = skipWhitespace(cleaned, eq + 1);
    if (
      isHookCallAt(cleaned, rhs, [
        "useTheme",
        "useRoute",
        "useSearchParams",
        "useParams",
        "usePathname",
      ])
    ) {
      explicitDynamicIdents.add(idMatch[0]);
    }
    HOOK_DECL_RE.lastIndex = eq + 1;
  }
}

function skipWhitespace(s: string, idx: number): number {
  let i = idx;
  while (i < s.length && isWsAt(s, i)) i++;
  return i;
}

function prevNonWhitespaceIndex(s: string, idx: number): number {
  let i = idx - 1;
  while (i >= 0 && isWsAt(s, i)) i--;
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
      const idMatch = matchSticky(IDENT_STICKY_RE, s, afterDot);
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
  const numMatch = matchSticky(NUM_STICKY_RE, s, pos);
  if (numMatch) return pos + numMatch[0].length;
  const idMatch = matchSticky(IDENT_STICKY_RE, s, pos);
  if (idMatch) {
    return scanMemberCallChain(s, pos + idMatch[0].length).end;
  }
  return null;
}

const SHADOWABLE_AMBIENT_IDENTS = new Set(["params", "state", "model"]);

interface LocalShadowScope {
  start: number;
  end: number;
  shadowed: ReadonlySet<string>;
}

interface LocalDynamicScope {
  start: number;
  end: number;
  idents: Set<string>;
}

const STRICT_DYNAMIC_PROP_TYPES = new Set([
  "BoolInput",
  "BoolExpr",
  "StrExpr",
  "NumExpr",
  "ListExpr",
  "OptionExpr",
  "StructStateProxy",
  "UiStateExpr",
  "SymbolicRoute",
  "SymbolicTheme",
  "SymbolicParams",
  "SymbolicSearchParams",
]);

function isPrecededByTypeof(s: string, identStart: number): boolean {
  const prevIdx = prevNonWhitespaceIndex(s, identStart);
  if (prevIdx < 5) return false;
  let wStart = prevIdx;
  while (wStart > 0 && /[\w$]/.test(s[wStart - 1]!)) wStart--;
  return s.slice(wStart, prevIdx + 1) === "typeof";
}

function extractArrowParamNames(paramList: string): string[] {
  const names: string[] = [];
  for (const raw of splitTopLevelParams(paramList)) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const m = /^(?:\.\.\.\s*)?([A-Za-z_$][\w$]*)/.exec(trimmed);
    if (m && m[1] !== "_") names.push(m[1]!);
  }
  return names;
}

function parseArrowAt(
  s: string,
  startPos: number,
): { params: string[]; bodyStart: number; bodyEnd: number } | null {
  let pos = skipWhitespace(s, startPos);
  if (pos >= s.length) return null;
  let params: string[] = [];
  if (s[pos] === "(") {
    const closeParen = findMatchingBracket(s, pos, "(", ")");
    if (closeParen === -1) return null;
    params = extractArrowParamNames(s.slice(pos + 1, closeParen));
    pos = skipWhitespace(s, closeParen + 1);
    // Optional return type annotation before `=>`.
    if (s[pos] === ":") {
      let depth = 0;
      let angle = 0;
      while (pos < s.length - 1) {
        const ch = s[pos]!;
        if (ch === "(" || ch === "[" || ch === "{") depth++;
        else if (ch === ")" || ch === "]" || ch === "}") {
          if (depth > 0) depth--;
        } else if (depth === 0) {
          if (ch === "<") angle++;
          else if (ch === ">" && s[pos - 1] !== "=" && angle > 0) angle--;
          else if (angle === 0 && ch === "=" && s[pos + 1] === ">") break;
        }
        pos++;
      }
    }
  } else {
    const single = matchSticky(IDENT_STICKY_RE, s, pos);
    if (!single) return null;
    if (single[0] !== "_") params = [single[0]!];
    pos = skipWhitespace(s, pos + single[0].length);
  }
  if (s[pos] !== "=" || s[pos + 1] !== ">") return null;
  const bodyStart = skipWhitespace(s, pos + 2);
  if (bodyStart >= s.length) return null;
  const bodyEnd =
    s[bodyStart] === "{"
      ? findMatchingBracket(s, bodyStart, "{", "}")
      : findArrowExprBodyEnd(s, bodyStart);
  if (bodyEnd <= bodyStart) return null;
  return { params, bodyStart, bodyEnd };
}

function isStrictDynamicTypeAnnotation(typeExpr: string): boolean {
  const trimmed = typeExpr.trim();
  if (!trimmed) return false;
  if (/\b(?:undefined|null)\b/.test(trimmed)) return false;
  const baseMatch = /^(?:readonly\s+)?([A-Za-z_$][\w$]*)/.exec(trimmed);
  if (!baseMatch) return false;
  return STRICT_DYNAMIC_PROP_TYPES.has(baseMatch[1]!);
}

function collectTypedObjectProps(typeBody: string): Set<string> {
  const dynamicProps = new Set<string>();
  const entries: string[] = [];
  let p = 0;
  let b = 0;
  let c = 0;
  let a = 0;
  let start = 0;
  for (let i = 0; i < typeBody.length; i++) {
    const ch = typeBody[i]!;
    if (ch === "(") p++;
    else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++;
    else if (ch === "]" && b > 0) b--;
    else if (ch === "{") c++;
    else if (ch === "}" && c > 0) c--;
    else if (ch === "<") a++;
    else if (ch === ">" && typeBody[i - 1] !== "=" && a > 0) a--;
    else if ((ch === ";" || ch === "," || ch === "\n") && p === 0 && b === 0 && c === 0 && a === 0) {
      entries.push(typeBody.slice(start, i));
      start = i + 1;
    }
  }
  entries.push(typeBody.slice(start));

  for (const entry of entries) {
    const m = /^\s*(?:readonly\s+)?([A-Za-z_$][\w$]*)(\??)\s*:\s*([\s\S]+)$/.exec(entry);
    if (!m) continue;
    const propName = m[1]!;
    const isOptional = m[2] === "?";
    const typeExpr = m[3]!;
    if (!isOptional && isStrictDynamicTypeAnnotation(typeExpr)) {
      dynamicProps.add(propName);
    }
  }
  return dynamicProps;
}

function collectNamedInterfaceDynamicProps(cleaned: string): Map<string, Set<string>> {
  const map = new Map<string, Set<string>>();
  IFACE_DECL_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = IFACE_DECL_RE.exec(cleaned)) !== null) {
    const name = m[1]!;
    const braceStart = m.index + m[0].length - 1;
    const braceEnd = findMatchingBracket(cleaned, braceStart, "{", "}");
    if (braceEnd === -1) continue;
    const props = collectTypedObjectProps(cleaned.slice(braceStart + 1, braceEnd));
    if (props.size > 0) map.set(name, props);
  }
  return map;
}

function extractDynamicParamIdents(
  paramList: string,
  ifaceProps: ReadonlyMap<string, Set<string>>,
): Set<string> {
  const out = new Set<string>();
  for (const rawParam of splitTopLevelParams(paramList)) {
    const trimmed = rawParam.trim();
    if (!trimmed) continue;

    if (trimmed.startsWith("{")) {
      const closeBrace = findMatchingBracket(trimmed, 0, "{", "}");
      if (closeBrace === -1) continue;
      const destructInner = trimmed.slice(1, closeBrace);
      const afterBrace = trimmed.slice(closeBrace + 1).trim();
      if (!afterBrace.startsWith(":")) continue;
      const typePart = afterBrace.slice(1).trim();

      let dynamicPropNames: Set<string> | undefined;
      if (typePart.startsWith("{")) {
        const typeEnd = findMatchingBracket(typePart, 0, "{", "}");
        if (typeEnd !== -1) {
          dynamicPropNames = collectTypedObjectProps(typePart.slice(1, typeEnd));
        }
      } else {
        const typeNameMatch = /^([A-Za-z_$][\w$]*)/.exec(typePart);
        if (typeNameMatch) {
          dynamicPropNames = ifaceProps.get(typeNameMatch[1]!);
        }
      }
      if (!dynamicPropNames || dynamicPropNames.size === 0) continue;

      for (const propEntry of splitTopLevelParams(destructInner)) {
        const pTrim = propEntry.trim();
        if (!pTrim || pTrim.startsWith("...")) continue;
        // Handle `{ active }`, `{ active = false }`, `{ active: isActive }`, `{ active: isActive = false }`
        const colonIdx = pTrim.indexOf(":");
        if (colonIdx !== -1) {
          const origName = pTrim.slice(0, colonIdx).trim();
          const aliasMatch = /^([A-Za-z_$][\w$]*)/.exec(pTrim.slice(colonIdx + 1).trim());
          if (dynamicPropNames.has(origName) && aliasMatch) {
            out.add(aliasMatch[1]!);
          }
        } else {
          const nameMatch = /^([A-Za-z_$][\w$]*)/.exec(pTrim);
          if (nameMatch && dynamicPropNames.has(nameMatch[1]!)) {
            out.add(nameMatch[1]!);
          }
        }
      }
      continue;
    }

    // Direct typed parameter: `active: BoolInput` / `flag: BoolExpr`
    const directMatch = /^([A-Za-z_$][\w$]*)(\??)\s*:\s*([\s\S]+)$/.exec(trimmed);
    if (directMatch && directMatch[2] !== "?") {
      const typeWithoutDefault = directMatch[3]!.split("=")[0]!.trim();
      if (isStrictDynamicTypeAnnotation(typeWithoutDefault)) {
        out.add(directMatch[1]!);
      }
    }
  }
  return out;
}

function collectDynamicScopes(cleaned: string): LocalDynamicScope[] {
  const scopes: LocalDynamicScope[] = [];

  // 1. `<For ...>{(item, index) => ...}</For>` callback scopes
  if (cleaned.includes("<For")) {
    FOR_TAG_RE.lastIndex = 0;
    let m: RegExpExecArray | null;
    while ((m = FOR_TAG_RE.exec(cleaned)) !== null) {
      const closeTag = findMatchingAngle(cleaned, m.index);
      if (closeTag === -1) continue;
      if (cleaned[closeTag - 1] === "/") continue;
      const afterTag = skipWhitespace(cleaned, closeTag + 1);
      if (cleaned[afterTag] !== "{") continue;
      const arrow = parseArrowAt(cleaned, afterTag + 1);
      if (arrow && arrow.params.length > 0) {
        scopes.push({
          start: arrow.bodyStart,
          end: arrow.bodyEnd,
          idents: new Set(arrow.params),
        });
      }
    }
  }

  // 2. `.each((item, index) => ...)` callback scopes
  if (cleaned.includes(".each")) {
    EACH_CALL_RE.lastIndex = 0;
    let m: RegExpExecArray | null;
    while ((m = EACH_CALL_RE.exec(cleaned)) !== null) {
      const openParen = m.index + m[0].length - 1;
      const arrow = parseArrowAt(cleaned, openParen + 1);
      if (arrow && arrow.params.length > 0) {
        scopes.push({
          start: arrow.bodyStart,
          end: arrow.bodyEnd,
          idents: new Set(arrow.params),
        });
      }
    }
  }

  // 3. Component / helper functions with non-optional Draki dynamic prop types
  if (!STRICT_DYNAMIC_PROP_TYPE_RE.test(cleaned)) {
    return scopes;
  }
  const ifaceProps = collectNamedInterfaceDynamicProps(cleaned);
  FUNCTION_KW_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = FUNCTION_KW_RE.exec(cleaned)) !== null) {
    let pos = skipWhitespace(cleaned, m.index + m[0].length);
    if (cleaned[pos] === "*") pos = skipWhitespace(cleaned, pos + 1);
    const nameMatch = matchSticky(IDENT_STICKY_RE, cleaned, pos);
    if (nameMatch) pos = skipWhitespace(cleaned, pos + nameMatch[0].length);
    if (cleaned[pos] === "<") {
      const closeAngle = findMatchingAngle(cleaned, pos);
      if (closeAngle === -1) continue;
      pos = skipWhitespace(cleaned, closeAngle + 1);
    }
    if (cleaned[pos] !== "(") continue;
    const closeParen = findMatchingBracket(cleaned, pos, "(", ")");
    if (closeParen === -1) continue;
    const dynParams = extractDynamicParamIdents(cleaned.slice(pos + 1, closeParen), ifaceProps);
    if (dynParams.size === 0) continue;
    const bodyStart = findFunctionBodyBrace(cleaned, closeParen + 1);
    if (bodyStart === -1) continue;
    const bodyEnd = findMatchingBracket(cleaned, bodyStart, "{", "}");
    if (bodyEnd === -1) continue;
    scopes.push({ start: bodyStart, end: bodyEnd, idents: dynParams });
  }

  let arrowPos = cleaned.indexOf("=>");
  while (arrowPos !== -1) {
    const i = arrowPos;
    arrowPos = cleaned.indexOf("=>", i + 2);
    const prevIdx = prevNonWhitespaceIndex(cleaned, i);
    if (prevIdx < 0) continue;

    let openParen = -1;
    let closeParen = -1;
    if (cleaned[prevIdx] === ")") {
      openParen = findMatchingOpenParen(cleaned, prevIdx);
      closeParen = prevIdx;
    } else if (/[\w$]/.test(cleaned[prevIdx]!)) {
      let depth = 0;
      let angle = 0;
      let scan = prevIdx;
      while (scan >= 0) {
        const ch = cleaned[scan]!;
        if (ch === ")" || ch === "]" || ch === "}") depth++;
        else if (ch === "(" || ch === "[" || ch === "{") {
          if (depth === 0) break;
          depth--;
        } else if (depth === 0) {
          if (ch === ">") angle++;
          else if (ch === "<" && angle > 0) angle--;
          else if (angle === 0 && ch === ":") {
            const beforeColon = prevNonWhitespaceIndex(cleaned, scan);
            if (beforeColon >= 0 && cleaned[beforeColon] === ")") {
              openParen = findMatchingOpenParen(cleaned, beforeColon);
              closeParen = beforeColon;
            }
            break;
          } else if (angle === 0 && (ch === ";" || ch === "=")) {
            break;
          }
        }
        scan--;
      }
    }
    if (openParen === -1 || closeParen === -1) continue;
    const dynParams = extractDynamicParamIdents(cleaned.slice(openParen + 1, closeParen), ifaceProps);
    if (dynParams.size === 0) continue;
    const afterArrow = skipWhitespace(cleaned, i + 2);
    if (afterArrow >= cleaned.length) continue;
    const bodyEnd =
      cleaned[afterArrow] === "{"
        ? findMatchingBracket(cleaned, afterArrow, "{", "}")
        : findArrowExprBodyEnd(cleaned, afterArrow);
    if (bodyEnd > afterArrow) {
      scopes.push({ start: afterArrow, end: bodyEnd, idents: dynParams });
    }
  }

  return scopes;
}

function isDynamicInScope(
  offset: number,
  ident: string,
  scopes: readonly LocalDynamicScope[],
  allDynamicScopeIdents: ReadonlySet<string>,
): boolean {
  if (!allDynamicScopeIdents.has(ident)) return false;
  for (const s of scopes) {
    if (offset >= s.start && offset <= s.end && s.idents.has(ident)) {
      return true;
    }
  }
  return false;
}

function findMatchingAngle(s: string, openIdx: number): number {
  let depth = 0;
  let parenDepth = 0;
  let bracketDepth = 0;
  let braceDepth = 0;
  for (let i = openIdx; i < s.length; i++) {
    const c = s[i]!;
    if (c === "(") parenDepth++;
    else if (c === ")" && parenDepth > 0) parenDepth--;
    else if (c === "[") bracketDepth++;
    else if (c === "]" && bracketDepth > 0) bracketDepth--;
    else if (c === "{") braceDepth++;
    else if (c === "}" && braceDepth > 0) braceDepth--;
    else if (parenDepth === 0 && bracketDepth === 0 && braceDepth === 0) {
      if (c === "<") depth++;
      else if (c === ">" && s[i - 1] !== "-" && s[i - 1] !== "=" && depth > 0) {
        depth--;
        if (depth === 0) return i;
      }
    }
  }
  return -1;
}

function readPrevWord(s: string, endIdx: number): { word: string; start: number } | null {
  const last = prevNonWhitespaceIndex(s, endIdx);
  if (last < 0 || !/[\w$]/.test(s[last]!)) return null;
  let start = last;
  while (start > 0 && /[\w$]/.test(s[start - 1]!)) start--;
  return { word: s.slice(start, last + 1), start };
}

function isPrecededByExportDefault(s: string, pos: number): boolean {
  const w1 = readPrevWord(s, pos);
  if (!w1) return false;
  if (w1.word === "async") {
    return isPrecededByExportDefault(s, w1.start);
  }
  if (w1.word !== "default") return false;
  const w2 = readPrevWord(s, w1.start);
  return w2?.word === "export";
}

function splitTopLevelParams(paramList: string): string[] {
  const parts: string[] = [];
  let p = 0;
  let b = 0;
  let c = 0;
  let a = 0;
  let start = 0;
  for (let i = 0; i < paramList.length; i++) {
    const ch = paramList[i]!;
    if (ch === "(") p++;
    else if (ch === ")" && p > 0) p--;
    else if (ch === "[") b++;
    else if (ch === "]" && b > 0) b--;
    else if (ch === "{") c++;
    else if (ch === "}" && c > 0) c--;
    else if (p === 0 && b === 0 && c === 0) {
      if (ch === "<") a++;
      else if (ch === ">" && paramList[i - 1] !== "-" && paramList[i - 1] !== "=" && a > 0) a--;
      else if (ch === "," && a === 0) {
        parts.push(paramList.slice(start, i));
        start = i + 1;
      }
    }
  }
  parts.push(paramList.slice(start));
  return parts;
}

function extractDirectShadowedParams(
  paramList: string,
  shadowable: ReadonlySet<string>,
): Set<string> {
  const out = new Set<string>();
  for (const rawPart of splitTopLevelParams(paramList)) {
    const trimmed = rawPart.trim().replace(/^\.\.\.\s*/, "");
    if (!trimmed || trimmed.startsWith("{") || trimmed.startsWith("[")) continue;
    const idMatch = /^([A-Za-z_$][\w$]*)\s*(?:\?|[:=]|$)/.exec(trimmed);
    if (idMatch && shadowable.has(idMatch[1]!)) {
      out.add(idMatch[1]!);
    }
  }
  return out;
}

function findMatchingOpenParen(s: string, closeIdx: number): number {
  let depth = 0;
  for (let i = closeIdx; i >= 0; i--) {
    const c = s[i]!;
    if (c === ")") depth++;
    else if (c === "(") {
      depth--;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function findFunctionBodyBrace(s: string, startAfterCloseParen: number): number {
  let p = 0;
  let b = 0;
  let a = 0;
  let inReturnType = false;
  let returnBraceDepth = 0;
  for (let i = startAfterCloseParen; i < s.length; i++) {
    const c = s[i]!;
    if (c === "(") p++;
    else if (c === ")" && p > 0) p--;
    else if (c === "[") b++;
    else if (c === "]" && b > 0) b--;
    else if (p === 0 && b === 0) {
      if (c === "<") a++;
      else if (c === ">" && s[i - 1] !== "-" && s[i - 1] !== "=" && a > 0) a--;
      else if (a === 0) {
        if (c === ":" && !inReturnType) {
          inReturnType = true;
          continue;
        }
        if (c === ";") return -1;
        if (c === "{") {
          if (inReturnType) {
            const prevIdx = prevNonWhitespaceIndex(s, i);
            const prevCh = prevIdx >= 0 ? s[prevIdx]! : "";
            // Object type literal in return type annotation (`: { a: number } {`) vs function body brace.
            if (prevCh === ":" || prevCh === "|" || prevCh === "&" || prevCh === "<" || prevCh === "(") {
              returnBraceDepth++;
              continue;
            }
          }
          if (returnBraceDepth === 0) return i;
        } else if (c === "}" && returnBraceDepth > 0) {
          returnBraceDepth--;
        }
      }
    }
  }
  return -1;
}

function findArrowExprBodyEnd(s: string, start: number): number {
  let p = 0;
  let b = 0;
  let c = 0;
  for (let i = start; i < s.length; i++) {
    const ch = s[i]!;
    if (ch === "(") p++;
    else if (ch === ")") {
      if (p === 0) return i;
      p--;
    } else if (ch === "[") b++;
    else if (ch === "]") {
      if (b === 0) return i;
      b--;
    } else if (ch === "{") c++;
    else if (ch === "}") {
      if (c === 0) return i;
      c--;
    } else if (p === 0 && b === 0 && c === 0 && (ch === ";" || ch === ",")) {
      return i;
    }
  }
  return s.length;
}

function collectLocalShadowScopes(cleaned: string, shadowable: ReadonlySet<string>): LocalShadowScope[] {
  const scopes: LocalShadowScope[] = [];
  if (shadowable.size === 0) return scopes;

  // 1. Non-default-export `function` declarations/expressions with direct `params` / `state` / `model` parameters.
  FUNCTION_KW_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = FUNCTION_KW_RE.exec(cleaned)) !== null) {
    if (isPrecededByExportDefault(cleaned, m.index)) continue;
    let pos = skipWhitespace(cleaned, m.index + m[0].length);
    if (cleaned[pos] === "*") pos = skipWhitespace(cleaned, pos + 1);
    const nameMatch = matchSticky(IDENT_STICKY_RE, cleaned, pos);
    if (nameMatch) {
      pos = skipWhitespace(cleaned, pos + nameMatch[0].length);
    }
    if (cleaned[pos] === "<") {
      const closeAngle = findMatchingAngle(cleaned, pos);
      if (closeAngle === -1) continue;
      pos = skipWhitespace(cleaned, closeAngle + 1);
    }
    if (cleaned[pos] !== "(") continue;
    const closeParen = findMatchingBracket(cleaned, pos, "(", ")");
    if (closeParen === -1) continue;
    const shadowed = extractDirectShadowedParams(cleaned.slice(pos + 1, closeParen), shadowable);
    if (shadowed.size === 0) continue;
    const bodyStart = findFunctionBodyBrace(cleaned, closeParen + 1);
    if (bodyStart === -1) continue;
    const bodyEnd = findMatchingBracket(cleaned, bodyStart, "{", "}");
    if (bodyEnd === -1) continue;
    scopes.push({ start: bodyStart, end: bodyEnd, shadowed });
  }

  // 2. Non-default-export arrow functions with direct `params` / `state` / `model` parameters.
  let arrowPos = cleaned.indexOf("=>");
  while (arrowPos !== -1) {
    const i = arrowPos;
    arrowPos = cleaned.indexOf("=>", i + 2);
    const prevIdx = prevNonWhitespaceIndex(cleaned, i);
    if (prevIdx < 0) continue;

    let shadowed: Set<string> | null = null;
    let paramStart = -1;

    if (cleaned[prevIdx] === ")") {
      const openParen = findMatchingOpenParen(cleaned, prevIdx);
      if (openParen !== -1) {
        paramStart = openParen;
        shadowed = extractDirectShadowedParams(cleaned.slice(openParen + 1, prevIdx), shadowable);
      }
    } else if (/[\w$]/.test(cleaned[prevIdx]!)) {
      let wStart = prevIdx;
      while (wStart > 0 && /[\w$]/.test(cleaned[wStart - 1]!)) wStart--;
      const word = cleaned.slice(wStart, prevIdx + 1);
      const beforeWord = prevNonWhitespaceIndex(cleaned, wStart);
      if (
        shadowable.has(word) &&
        (beforeWord < 0 || (cleaned[beforeWord] !== "." && cleaned[beforeWord] !== ":"))
      ) {
        paramStart = wStart;
        shadowed = new Set([word]);
      } else {
        // Check for typed return annotation `(...): ReturnType => ...`.
        let depth = 0;
        let angle = 0;
        let scan = prevIdx;
        while (scan >= 0) {
          const ch = cleaned[scan]!;
          if (ch === ")" || ch === "]" || ch === "}") depth++;
          else if (ch === "(" || ch === "[" || ch === "{") {
            if (depth === 0) break;
            depth--;
          } else if (depth === 0) {
            if (ch === ">") angle++;
            else if (ch === "<" && angle > 0) angle--;
            else if (angle === 0 && ch === ":") {
              const beforeColon = prevNonWhitespaceIndex(cleaned, scan);
              if (beforeColon >= 0 && cleaned[beforeColon] === ")") {
                const openParen = findMatchingOpenParen(cleaned, beforeColon);
                if (openParen !== -1) {
                  paramStart = openParen;
                  shadowed = extractDirectShadowedParams(cleaned.slice(openParen + 1, beforeColon), shadowable);
                }
              }
              break;
            } else if (angle === 0 && (ch === ";" || ch === "=")) {
              break;
            }
          }
          scan--;
        }
      }
    }

    if (!shadowed || shadowed.size === 0 || paramStart === -1) continue;
    if (isPrecededByExportDefault(cleaned, paramStart)) continue;

    const afterArrow = skipWhitespace(cleaned, i + 2);
    if (afterArrow >= cleaned.length) continue;
    const bodyEnd =
      cleaned[afterArrow] === "{"
        ? findMatchingBracket(cleaned, afterArrow, "{", "}")
        : findArrowExprBodyEnd(cleaned, afterArrow);
    if (bodyEnd > afterArrow) {
      scopes.push({ start: afterArrow, end: bodyEnd, shadowed });
    }
  }

  return scopes;
}

function buildShadowedIdentIndex(scopes: readonly LocalShadowScope[]): Set<string> {
  const index = new Set<string>();
  for (const s of scopes) {
    for (const id of s.shadowed) index.add(id);
  }
  return index;
}

function isShadowedAt(
  offset: number,
  ident: string,
  scopes: readonly LocalShadowScope[],
  allShadowedIdents: ReadonlySet<string>,
): boolean {
  if (scopes.length === 0 || !allShadowedIdents.has(ident)) return false;
  for (const s of scopes) {
    if (offset >= s.start && offset <= s.end && s.shadowed.has(ident)) {
      return true;
    }
  }
  return false;
}

function containsDynamicTarget(
  expr: string,
  explicitDynamicIdents: ReadonlySet<string>,
  ambientRootIdents: ReadonlySet<string>,
  baseOffset: number,
  shadowScopes: readonly LocalShadowScope[],
  allShadowedIdents: ReadonlySet<string>,
  dynamicScopes: readonly LocalDynamicScope[],
  allDynamicScopeIdents: ReadonlySet<string>,
  candidateRe: RegExp | null,
): boolean {
  if (!candidateRe) return false;
  candidateRe.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = candidateRe.exec(expr)) !== null) {
    const ident = m[0]!;
    const start = m.index;
    const prevIdx = prevNonWhitespaceIndex(expr, start);
    if (prevIdx >= 0 && expr[prevIdx] === ".") continue;
    if (isPrecededByTypeof(expr, start)) continue;
    if (isShadowedAt(baseOffset + start, ident, shadowScopes, allShadowedIdents)) continue;

    if (
      explicitDynamicIdents.has(ident) ||
      isDynamicInScope(baseOffset + start, ident, dynamicScopes, allDynamicScopeIdents)
    ) {
      return true;
    }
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
 * `useParams`, `usePathname`), `<For>`/`.each()` callbacks, typed dynamic component
 * props, and aliased `.draki/*.gen` model imports, which Proxy/object traps alone
 * cannot intercept because every object is truthy in JS.
 */
function propagateDynamicAliases(
  cleaned: string,
  explicitDynamicIdents: Set<string>,
  ambientRootIdents: ReadonlySet<string>,
  shadowScopes: readonly LocalShadowScope[],
  allShadowedIdents: ReadonlySet<string>,
  dynamicScopes: readonly LocalDynamicScope[],
  allDynamicScopeIdents: Set<string>,
): boolean {
  let addedGlobalIdent = false;
  let changed = true;
  for (let pass = 0; changed && pass < 8; pass++) {
    changed = false;
    const candidateRe = buildCandidateIdentRegex(
      explicitDynamicIdents,
      ambientRootIdents,
      allDynamicScopeIdents,
    );
    if (!candidateRe) break;

    ALIAS_DECL_RE.lastIndex = 0;
    let m: RegExpExecArray | null;
    while ((m = ALIAS_DECL_RE.exec(cleaned)) !== null) {
      const name = m[1]!;
      const eq = findInitializerEq(cleaned, m.index + m[0].length);
      if (eq === -1) continue;
      const rhsStart = eq + 1;
      const rhsEnd = readSimpleRhsEnd(cleaned, rhsStart);
      const rhs = cleaned.slice(rhsStart, rhsEnd);
      if (
        !containsDynamicTarget(
          rhs,
          explicitDynamicIdents,
          ambientRootIdents,
          rhsStart,
          shadowScopes,
          allShadowedIdents,
          dynamicScopes,
          allDynamicScopeIdents,
          candidateRe,
        )
      ) {
        continue;
      }
      // If the alias is declared inside a scoped dynamic region (e.g. `<For>` callback
      // or a component with dynamic props), attach it to that scope rather than globally.
      let enclosing: LocalDynamicScope | undefined;
      for (const sc of dynamicScopes) {
        if (m.index >= sc.start && m.index <= sc.end) {
          if (!enclosing || sc.end - sc.start < enclosing.end - enclosing.start) {
            enclosing = sc;
          }
        }
      }
      if (enclosing) {
        if (!enclosing.idents.has(name)) {
          enclosing.idents.add(name);
          allDynamicScopeIdents.add(name);
          changed = true;
        }
      } else if (!explicitDynamicIdents.has(name)) {
        explicitDynamicIdents.add(name);
        addedGlobalIdent = true;
        changed = true;
      }
    }
  }
  return addedGlobalIdent;
}

function shadowableIdents(
  explicitDynamicIdents: ReadonlySet<string>,
): Set<string> {
  return new Set([...SHADOWABLE_AMBIENT_IDENTS, ...explicitDynamicIdents]);
}

export function assertNoDynamicStateBranching(
  sourceCode: string,
  filePath: string,
): void {
  if (!DYNAMIC_TRIGGER_FAST_PATH_RE.test(sourceCode)) {
    return;
  }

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
  const dynamicScopes = collectDynamicScopes(cleaned);
  const allDynamicScopeIdents = new Set<string>();
  for (const sc of dynamicScopes) {
    for (const id of sc.idents) allDynamicScopeIdents.add(id);
  }
  let shadowScopes = collectLocalShadowScopes(cleaned, shadowableIdents(explicitDynamicIdents));
  let allShadowedIdents = buildShadowedIdentIndex(shadowScopes);
  const addedGlobal = propagateDynamicAliases(
    cleaned,
    explicitDynamicIdents,
    ambientRootIdents,
    shadowScopes,
    allShadowedIdents,
    dynamicScopes,
    allDynamicScopeIdents,
  );
  if (addedGlobal) {
    shadowScopes = collectLocalShadowScopes(cleaned, shadowableIdents(explicitDynamicIdents));
    allShadowedIdents = buildShadowedIdentIndex(shadowScopes);
  }

  const candidateRe = buildCandidateIdentRegex(
    explicitDynamicIdents,
    ambientRootIdents,
    allDynamicScopeIdents,
  );
  if (!candidateRe) return;

  // 1. Check `if (...)` conditions using balanced parentheses.
  let m: RegExpExecArray | null;
  if (cleaned.includes("if")) {
    IF_STMT_RE.lastIndex = 0;
    while ((m = IF_STMT_RE.exec(cleaned)) !== null) {
      const openIdx = m.index + m[0].length - 1;
      const closeIdx = findMatchingBracket(cleaned, openIdx, "(", ")");
      if (closeIdx === -1) continue;
      const cond = cleaned.slice(openIdx + 1, closeIdx);
      if (
        containsDynamicTarget(
          cond,
          explicitDynamicIdents,
          ambientRootIdents,
          openIdx + 1,
          shadowScopes,
          allShadowedIdents,
          dynamicScopes,
          allDynamicScopeIdents,
          candidateRe,
        )
      ) {
        throw new StaticEvalError(
          `Static guard violation in ${filePath}: detected JS 'if' statement branching on symbolic state/model/params ("if (${cond.trim()})"). ` +
            `Use .branch(whenTrue, whenFalse) or <Show when={...}> instead.`,
        );
      }
    }
  }

  if (cleaned.includes("switch")) {
    SWITCH_STMT_RE.lastIndex = 0;
    while ((m = SWITCH_STMT_RE.exec(cleaned)) !== null) {
      const openIdx = m.index + m[0].length - 1;
      const closeIdx = findMatchingBracket(cleaned, openIdx, "(", ")");
      if (closeIdx === -1) continue;
      const cond = cleaned.slice(openIdx + 1, closeIdx);
      if (
        containsDynamicTarget(
          cond,
          explicitDynamicIdents,
          ambientRootIdents,
          openIdx + 1,
          shadowScopes,
          allShadowedIdents,
          dynamicScopes,
          allDynamicScopeIdents,
          candidateRe,
        )
      ) {
        throw new StaticEvalError(
          `Static guard violation in ${filePath}: detected JS 'switch' statement on symbolic state/model/params ("switch (${cond.trim()})"). ` +
            `Use .eq()/.branch() or <Show when={...}> instead.`,
        );
      }
    }
  }

  if (cleaned.includes("Boolean")) {
    BOOLEAN_CALL_RE.lastIndex = 0;
    while ((m = BOOLEAN_CALL_RE.exec(cleaned)) !== null) {
      const openIdx = m.index + m[0].length - 1;
      const closeIdx = findMatchingBracket(cleaned, openIdx, "(", ")");
      if (closeIdx === -1) continue;
      const inner = cleaned.slice(openIdx + 1, closeIdx);
      if (
        containsDynamicTarget(
          inner,
          explicitDynamicIdents,
          ambientRootIdents,
          openIdx + 1,
          shadowScopes,
          allShadowedIdents,
          dynamicScopes,
          allDynamicScopeIdents,
          candidateRe,
        )
      ) {
        throw new StaticEvalError(
          `Static guard violation in ${filePath}: detected JS Boolean() coercion on symbolic state/model/params ("Boolean(${inner.trim()})"). ` +
            `Use .eq()/.not() or <Show when={...}> instead.`,
        );
      }
    }
  }

  // 2. Check parenthesized negation `!(...)`.
  if (cleaned.includes("!")) {
    PAREN_BANG_RE.lastIndex = 0;
    while ((m = PAREN_BANG_RE.exec(cleaned)) !== null) {
      if (!isUnaryBangAt(cleaned, m.index)) continue;
      const openIdx = m.index + m[0].length - 1;
      const closeIdx = findMatchingBracket(cleaned, openIdx, "(", ")");
      if (closeIdx === -1) continue;
      const inner = cleaned.slice(openIdx + 1, closeIdx);
      if (
        containsDynamicTarget(
          inner,
          explicitDynamicIdents,
          ambientRootIdents,
          openIdx + 1,
          shadowScopes,
          allShadowedIdents,
          dynamicScopes,
          allDynamicScopeIdents,
          candidateRe,
        )
      ) {
        throw new StaticEvalError(
          `Static guard violation in ${filePath}: detected JS boolean negation on symbolic state/model/params ("!(${inner.trim()})"). ` +
            `Use .not() or <Show> instead.`,
        );
      }
    }
  }

  // 3. Check direct negation (`!x`), ternary (`x ? ...`), and logical (`x &&`, `x ||`)
  //    on all guarded identifiers and their member/call chains (including inside `${...}`).
  candidateRe.lastIndex = 0;
  while ((m = candidateRe.exec(cleaned)) !== null) {
    const ident = m[0]!;
    const start = m.index;
    const end = start + ident.length;

    const isExplicit =
      explicitDynamicIdents.has(ident) ||
      isDynamicInScope(start, ident, dynamicScopes, allDynamicScopeIdents);
    const isAmbient = ambientRootIdents.has(ident);
    if (!isExplicit && !isAmbient) continue;

    // Ignore property accesses like `props.open` or `foo.model`.
    const prevIdx = prevNonWhitespaceIndex(cleaned, start);
    if (prevIdx >= 0 && cleaned[prevIdx] === ".") continue;

    // Allow `typeof x === "boolean"` compile-time type narrowing on `BoolInput` props.
    if (isPrecededByTypeof(cleaned, start)) continue;

    // Ignore local helper function parameters explicitly shadowing `params`/`state`/`model`.
    if (isShadowedAt(start, ident, shadowScopes, allShadowedIdents)) continue;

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

    let consumedComparison = false;
    if (eligibleForStrictChecks) {
      for (const cmpOp of COMPARISON_OPS) {
        if (cleaned.startsWith(cmpOp, branchPos)) {
          const rhsEnd = skipSimpleComparisonRhs(cleaned, branchPos + cmpOp.length);
          if (rhsEnd !== null) {
            branchSnippet = cleaned.slice(start, rhsEnd).trim();
            branchPos = skipWhitespace(cleaned, rhsEnd);
            consumedComparison = true;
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

    if (cleaned.startsWith("??", branchPos)) {
      throw new StaticEvalError(
        `Static guard violation in ${filePath}: detected JS nullish coalescing on symbolic state/model/params ("${branchSnippet} ??"). ` +
          `Use .unwrapOr() or <Show when={...}> instead.`,
      );
    }

    if (consumedComparison) {
      throw new StaticEvalError(
        `Static guard violation in ${filePath}: detected JS comparison on symbolic state/model/params ("${branchSnippet}"). ` +
          `Use .eq()/.gt()/.lt() (or another draki_ops comparison) instead of JS comparison operators.`,
      );
    }
  }
}
