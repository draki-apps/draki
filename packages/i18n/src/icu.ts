import { StaticEvalError } from "@draki/core";
import { cldrPluralCategory, type PluralCategory } from "./locale.ts";

export type PluralSelector =
  | { kind: "exact"; value: number }
  | { kind: "category"; category: PluralCategory };

export interface PluralBranch {
  readonly selector: PluralSelector;
  readonly tokens: readonly IcuToken[];
}

export interface SelectBranch {
  readonly caseName: string;
  readonly tokens: readonly IcuToken[];
}

export type IcuToken =
  | { kind: "literal"; value: string }
  | { kind: "pound" }
  | { kind: "variable"; name: string }
  | { kind: "plural"; variable: string; offset: number; branches: readonly PluralBranch[] }
  | { kind: "select"; variable: string; branches: readonly SelectBranch[] };

const PLURAL_CATEGORIES: ReadonlySet<string> = new Set([
  "zero",
  "one",
  "two",
  "few",
  "many",
  "other",
]);

class IcuParser {
  private pos = 0;

  constructor(private readonly src: string) {}

  private fail(message: string): never {
    throw new StaticEvalError(`Invalid ICU message template "${this.src}": ${message}.`);
  }

  private peek(): string | undefined {
    return this.src[this.pos];
  }

  private peekSecond(): string | undefined {
    return this.src[this.pos + 1];
  }

  private skipWhitespace(): void {
    while (this.pos < this.src.length && /\s/.test(this.src[this.pos]!)) {
      this.pos += 1;
    }
  }

  private expectChar(expected: string): void {
    if (this.src[this.pos] !== expected) {
      this.fail(`expected "${expected}"`);
    }
    this.pos += 1;
  }

  private parseIdentifier(): string {
    const start = this.pos;
    while (this.pos < this.src.length && /[A-Za-z0-9_.-]/.test(this.src[this.pos]!)) {
      this.pos += 1;
    }
    if (this.pos === start) this.fail("expected identifier");
    return this.src.slice(start, this.pos);
  }

  private parseSelectCase(): string {
    const start = this.pos;
    while (this.pos < this.src.length) {
      const ch = this.src[this.pos]!;
      if (/\s/.test(ch) || ch === "{" || ch === "}") break;
      this.pos += 1;
    }
    if (this.pos === start) this.fail("expected select branch case");
    return this.src.slice(start, this.pos);
  }

  private parseNumber(): number {
    const start = this.pos;
    if (this.peek() === "-") this.pos += 1;
    let sawDigit = false;
    let sawDot = false;
    while (this.pos < this.src.length) {
      const ch = this.src[this.pos]!;
      if (ch >= "0" && ch <= "9") {
        sawDigit = true;
        this.pos += 1;
      } else if (ch === "." && !sawDot) {
        sawDot = true;
        this.pos += 1;
      } else {
        break;
      }
    }
    if (!sawDigit) this.fail("expected numeric literal");
    const parsed = Number(this.src.slice(start, this.pos));
    if (!Number.isFinite(parsed)) this.fail("invalid numeric literal");
    return parsed;
  }

  public parseTopLevel(): IcuToken[] {
    const tokens = this.parseTokens(0, false, 0);
    if (this.pos < this.src.length) {
      this.fail('unexpected trailing closing brace "}"');
    }
    return tokens;
  }

  private countUnmatchedClosingBracesAhead(
    startPos: number,
    enclosingEscapedOpen: number,
  ): number {
    let i = startPos;
    let open = 0;
    let localEscapedOpen = 0;
    let outerEscapedOpen = enclosingEscapedOpen;
    let unmatchedCloses = 0;
    while (i < this.src.length) {
      const ch = this.src[i]!;
      const next = this.src[i + 1];
      if (ch === "{") {
        if (next === "{") {
          localEscapedOpen += 1;
          i += 2;
        } else {
          open += 1;
          i += 1;
        }
      } else if (ch === "}") {
        if (next === "}" && localEscapedOpen > 0) {
          localEscapedOpen -= 1;
          i += 2;
        } else if (open > 0) {
          open -= 1;
          i += 1;
        } else if (next === "}" && outerEscapedOpen > 0) {
          outerEscapedOpen -= 1;
          i += 2;
        } else {
          unmatchedCloses += 1;
          i += 1;
        }
      } else {
        i += 1;
      }
    }
    return unmatchedCloses;
  }

  private parseTokens(
    braceDepth: number,
    inPlural: boolean,
    enclosingEscapedOpen: number,
  ): IcuToken[] {
    const stopAtBrace = braceDepth > 0;
    const tokens: IcuToken[] = [];
    let literal = "";
    let localEscapedOpen = 0;

    const flush = () => {
      if (literal.length > 0) {
        tokens.push({ kind: "literal", value: literal });
        literal = "";
      }
    };

    while (this.pos < this.src.length) {
      const ch = this.src[this.pos]!;
      if (ch === "{") {
        if (this.peekSecond() === "{") {
          this.pos += 2;
          literal += "{";
          localEscapedOpen += 1;
        } else {
          flush();
          tokens.push(
            this.parsePlaceholder(
              braceDepth,
              inPlural,
              enclosingEscapedOpen + localEscapedOpen,
            ),
          );
        }
      } else if (ch === "}") {
        if (!stopAtBrace) {
          if (this.peekSecond() === "}") {
            this.pos += 2;
            literal += "}";
            if (localEscapedOpen > 0) localEscapedOpen -= 1;
          } else {
            this.fail('unmatched closing brace "}"');
          }
        } else if (
          this.peekSecond() === "}" &&
          this.countUnmatchedClosingBracesAhead(this.pos + 2, enclosingEscapedOpen) >= braceDepth
        ) {
          this.pos += 2;
          literal += "}";
          if (localEscapedOpen > 0) localEscapedOpen -= 1;
        } else {
          flush();
          return tokens;
        }
      } else if (ch === "\\" && inPlural && (this.peekSecond() === "#" || this.peekSecond() === "\\")) {
        literal += this.peekSecond()!;
        this.pos += 2;
      } else if (ch === "#" && inPlural) {
        this.pos += 1;
        flush();
        tokens.push({ kind: "pound" });
      } else {
        this.pos += 1;
        literal += ch;
      }
    }

    if (stopAtBrace) this.fail('unclosed "{" block');
    flush();
    return tokens;
  }

  private parsePlaceholder(
    braceDepth: number,
    inPlural: boolean,
    enclosingEscapedOpen: number,
  ): IcuToken {
    this.expectChar("{");
    this.skipWhitespace();
    const variable = this.parseIdentifier();
    this.skipWhitespace();

    const next = this.peek();
    if (next === "}") {
      this.pos += 1;
      return { kind: "variable", name: variable };
    }
    if (next === ",") {
      this.pos += 1;
      this.skipWhitespace();
      const kind = this.parseIdentifier();
      this.skipWhitespace();
      this.expectChar(",");
      this.skipWhitespace();
      if (kind === "plural") return this.parsePlural(variable, braceDepth + 1, enclosingEscapedOpen);
      if (kind === "select") {
        return this.parseSelect(variable, braceDepth + 1, inPlural, enclosingEscapedOpen);
      }
      this.fail(`unsupported ICU formatter kind "${kind}"`);
    }
    this.fail('expected "}" or "," after placeholder variable name');
  }

  private parsePlural(
    variable: string,
    braceDepth: number,
    enclosingEscapedOpen: number,
  ): IcuToken {
    let offset = 0;
    const branches: PluralBranch[] = [];
    let hasOther = false;

    this.skipWhitespace();
    if (this.src.startsWith("offset:", this.pos)) {
      this.pos += "offset:".length;
      this.skipWhitespace();
      offset = this.parseNumber();
      this.skipWhitespace();
    }

    while (this.pos < this.src.length) {
      const ch = this.peek();
      if (ch === "}") {
        this.pos += 1;
        if (!hasOther) this.fail('plural block must contain an "other" branch');
        return { kind: "plural", variable, offset, branches };
      }

      let selector: PluralSelector;
      if (ch === "=") {
        this.pos += 1;
        selector = { kind: "exact", value: this.parseNumber() };
      } else {
        const name = this.parseIdentifier();
        if (!PLURAL_CATEGORIES.has(name)) {
          this.fail(`unknown plural selector "${name}"`);
        }
        const category = name as PluralCategory;
        if (category === "other") hasOther = true;
        selector = { kind: "category", category };
      }

      this.skipWhitespace();
      this.expectChar("{");
      const tokens = this.parseTokens(braceDepth + 1, true, enclosingEscapedOpen);
      this.expectChar("}");
      branches.push({ selector, tokens });
      this.skipWhitespace();
    }

    this.fail("unclosed plural block");
  }

  private parseSelect(
    variable: string,
    braceDepth: number,
    inPlural: boolean,
    enclosingEscapedOpen: number,
  ): IcuToken {
    const branches: SelectBranch[] = [];
    let hasOther = false;

    this.skipWhitespace();
    while (this.pos < this.src.length) {
      if (this.peek() === "}") {
        this.pos += 1;
        if (!hasOther) this.fail('select block must contain an "other" branch');
        return { kind: "select", variable, branches };
      }
      const caseName = this.parseSelectCase();
      if (caseName === "other") hasOther = true;
      this.skipWhitespace();
      this.expectChar("{");
      const tokens = this.parseTokens(braceDepth + 1, inPlural, enclosingEscapedOpen);
      this.expectChar("}");
      branches.push({ caseName, tokens });
      this.skipWhitespace();
    }

    this.fail("unclosed select block");
  }
}

export function parseIcuTemplate(template: string): IcuToken[] {
  return new IcuParser(template).parseTopLevel();
}

function collectPlaceholders(tokens: readonly IcuToken[], out: Set<string>): void {
  for (const token of tokens) {
    if (token.kind === "variable") {
      out.add(token.name);
    } else if (token.kind === "plural") {
      out.add(token.variable);
      for (const branch of token.branches) collectPlaceholders(branch.tokens, out);
    } else if (token.kind === "select") {
      out.add(token.variable);
      for (const branch of token.branches) collectPlaceholders(branch.tokens, out);
    }
  }
}

export function extractPlaceholders(template: string): Set<string> {
  const out = new Set<string>();
  collectPlaceholders(parseIcuTemplate(template), out);
  return out;
}

export function pickStaticPluralBranch(
  branches: readonly PluralBranch[],
  locale: string,
  value: number,
  offset: number,
): PluralBranch | undefined {
  const exact = branches.find(
    (b) => b.selector.kind === "exact" && b.selector.value === value,
  );
  if (exact) return exact;

  const adjusted = value - offset;
  if (adjusted === 0) {
    const explicitZero = branches.find(
      (b) => b.selector.kind === "category" && b.selector.category === "zero",
    );
    if (explicitZero) return explicitZero;
  }

  const category = cldrPluralCategory(locale, adjusted);
  const byCategory = branches.find(
    (b) => b.selector.kind === "category" && b.selector.category === category,
  );
  if (byCategory) return byCategory;

  return branches.find(
    (b) => b.selector.kind === "category" && b.selector.category === "other",
  );
}

export function formatIcuStatic(
  locale: string,
  template: string,
  values: Readonly<Record<string, string | number | boolean>> = {},
): string {
  const render = (tokens: readonly IcuToken[], poundText?: string): string => {
    let out = "";
    for (const token of tokens) {
      switch (token.kind) {
        case "literal":
          out += token.value;
          break;
        case "pound":
          out += poundText ?? "#";
          break;
        case "variable": {
          const val = values[token.name];
          out += val !== undefined ? String(val) : `{${token.name}}`;
          break;
        }
        case "plural": {
          const raw = values[token.variable];
          const num =
            typeof raw === "number"
              ? raw
              : typeof raw === "string" && raw.trim() !== ""
                ? Number(raw)
                : Number.NaN;
          if (Number.isFinite(num)) {
            const branch = pickStaticPluralBranch(token.branches, locale, num, token.offset);
            if (branch) {
              out += render(branch.tokens, String(num - token.offset));
            }
          } else {
            const other = token.branches.find(
              (b) => b.selector.kind === "category" && b.selector.category === "other",
            );
            if (other) out += render(other.tokens, "#");
          }
          break;
        }
        case "select": {
          const raw = values[token.variable];
          const key = raw !== undefined ? String(raw) : undefined;
          const branch =
            (key !== undefined
              ? token.branches.find((b) => b.caseName === key)
              : undefined) ?? token.branches.find((b) => b.caseName === "other");
          if (branch) out += render(branch.tokens, poundText);
          break;
        }
      }
    }
    return out;
  };

  return render(parseIcuTemplate(template));
}
