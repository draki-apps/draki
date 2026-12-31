import { AsyncLocalStorage } from "node:async_hooks";

/**
 * Isolated per-evaluation compile-time session replacing process-global stacks
 * and counters. Stored in `AsyncLocalStorage` so concurrent `evaluatePageFile`
 * / `runWithEvalContext` runs cannot leak context, component frames, entry
 * directories, or lambda variable counters across one another.
 */
export interface EvalSession {
  readonly evalContextStack: unknown[];
  readonly contextValueStacks: Map<object, unknown[]>;
  readonly componentEvalStack: string[];
  readonly evalEntryDirStack: string[];
  lambdaVarCounter: number;
}

const SESSION_STORAGE_KEY = Symbol.for("draki.evalSessionStorage");
const SESSION_FALLBACK_KEY = Symbol.for("draki.evalSessionFallback");

const globalStore = globalThis as Record<symbol, unknown>;

function createEvalSession(): EvalSession {
  return {
    evalContextStack: [],
    contextValueStacks: new Map(),
    componentEvalStack: [],
    evalEntryDirStack: [],
    lambdaVarCounter: 0,
  };
}

function getSessionStorage(): AsyncLocalStorage<EvalSession> {
  let storage = globalStore[SESSION_STORAGE_KEY] as AsyncLocalStorage<EvalSession> | undefined;
  if (!storage) {
    storage = new AsyncLocalStorage<EvalSession>();
    globalStore[SESSION_STORAGE_KEY] = storage;
  }
  return storage;
}

function getFallbackSession(): EvalSession {
  let fallback = globalStore[SESSION_FALLBACK_KEY] as EvalSession | undefined;
  if (!fallback) {
    fallback = createEvalSession();
    globalStore[SESSION_FALLBACK_KEY] = fallback;
  }
  return fallback;
}

/** Returns the active `AsyncLocalStorage` session if inside `runInEvalSession`. */
export function getActiveEvalSession(): EvalSession | undefined {
  return getSessionStorage().getStore();
}

/**
 * Returns the active `EvalSession`, falling back to a default process session
 * only when helpers are called directly outside `runInEvalSession` / `runWithEvalContext`.
 */
export function getEvalSession(): EvalSession {
  return getSessionStorage().getStore() ?? getFallbackSession();
}

/** Runs `fn` inside a brand-new, isolated compile-time `EvalSession`. */
export function runInEvalSession<T>(fn: (session: EvalSession) => T): T {
  const session = createEvalSession();
  return getSessionStorage().run(session, () => fn(session));
}
