import {
  StaticEvalError,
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
  if (isPromiseLike(value)) {
    return "Promise / async value";
  }
  if (typeof value === "object" && value !== null) {
    const ctor = (value as { constructor?: { name?: string } }).constructor
      ?.name;
    return ctor && ctor !== "Object" ? `class instance (${ctor})` : "plain object";
  }
  return typeof value;
}

function stripCommentsAndStrings(source: string): string {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, " ")
    .replace(/\/\/[^\n]*/g, " ")
    .replace(/"(?:\\.|[^"\\])*"/g, '""')
    .replace(/'(?:\\.|[^'\\])*'/g, "''")
    .replace(/`(?:\\.|[^`\\])*`/g, "``");
}

/**
 * Lightweight static guard catching JS truthiness branching on symbolic `state`,
 * `model`, or `params` (e.g. `model.loading ? <A/> : <B/>` or `state.isEditing && <A/>`),
 * which Proxy/object traps alone cannot intercept because every object is truthy in JS.
 */
export function assertNoDynamicStateBranching(
  sourceCode: string,
  filePath: string,
): void {
  const cleaned = stripCommentsAndStrings(sourceCode);

  const ternaryMatch = cleaned.match(
    /\b(?:state|model|params)(?:\.[A-Za-z_$][\w$]*)+(?:\s*\?\s*(?!\.))/,
  );
  if (ternaryMatch) {
    throw new StaticEvalError(
      `Static guard violation in ${filePath}: detected JS ternary expression on symbolic state/model/params ("${ternaryMatch[0].trim()}"). ` +
        `Use .branch(whenTrue, whenFalse) or <Show when={...} fallback={...}> instead.`,
    );
  }

  const logicalMatch = cleaned.match(
    /\b(?:state|model|params)(?:\.[A-Za-z_$][\w$]*)*\s*(?:&&|\|\|)/,
  );
  if (logicalMatch) {
    throw new StaticEvalError(
      `Static guard violation in ${filePath}: detected JS logical branching on symbolic state/model/params ("${logicalMatch[0].trim()}"). ` +
        `Use .and()/.or()/.branch() or <Show when={...}> instead.`,
    );
  }

  const negationMatch = cleaned.match(
    /!\s*(?:state|model|params)(?:\.[A-Za-z_$][\w$]*)+/,
  );
  if (negationMatch) {
    throw new StaticEvalError(
      `Static guard violation in ${filePath}: detected JS boolean negation on symbolic state/model/params ("${negationMatch[0].trim()}"). ` +
        `Use .not() or <Show> instead.`,
    );
  }

  const ifMatch = cleaned.match(
    /\bif\s*\([^)]*\b(?:state|model|params)(?:\.[A-Za-z_$][\w$]*)+\b/,
  );
  if (ifMatch) {
    throw new StaticEvalError(
      `Static guard violation in ${filePath}: detected JS 'if' statement branching on symbolic state/model/params ("${ifMatch[0].trim()}"). ` +
        `Use .branch(whenTrue, whenFalse) or <Show when={...}> instead.`,
    );
  }
}
