import { dirname, win32 } from "node:path";
import { fileURLToPath } from "node:url";

const EVAL_ENTRY_DIR_STACK_KEY = Symbol.for("draki.evalEntryDirStack");
const evalEntryDirStack: string[] = ((
  globalThis as Record<symbol, string[] | undefined>
)[EVAL_ENTRY_DIR_STACK_KEY] ??= []);

const CORE_ROOT_PREFIX = (() => {
  try {
    if (typeof import.meta.url === "string" && import.meta.url.startsWith("file://")) {
      return `${dirname(fileURLToPath(import.meta.url)).replace(/\\/g, "/")}/`;
    }
  } catch {
    // Fall back to path-segment matching when import.meta.url is unavailable.
  }
  return "";
})();

export function withEvalEntryDir<T>(entryDir: string, fn: () => T): T {
  evalEntryDirStack.push(entryDir);
  try {
    return fn();
  } finally {
    evalEntryDirStack.pop();
  }
}

export function getActiveEvalEntryDir(): string | undefined {
  return evalEntryDirStack.length > 0
    ? evalEntryDirStack[evalEntryDirStack.length - 1]
    : undefined;
}

function isInternalCoreFrame(filePath: string): boolean {
  const normalized = filePath.replace(/\\/g, "/");
  if (normalized.startsWith("node:") || normalized.startsWith("internal/")) return true;
  if (CORE_ROOT_PREFIX && normalized.startsWith(CORE_ROOT_PREFIX)) return true;
  return (
    normalized.includes("/packages/core/src/") ||
    normalized.includes("/packages/core/dist/") ||
    normalized.includes("/node_modules/@draki/core/") ||
    normalized.includes("/@draki/core/src/") ||
    normalized.includes("/@draki/core/dist/")
  );
}

function extractStackFrameFile(line: string): string | undefined {
  const trimmed = line.trim();
  if (!trimmed.startsWith("at ")) return undefined;

  let locPart: string;
  if (trimmed.endsWith(")")) {
    // Use the first ` (` so paths containing ` (v2)` or `Program Files (x86)` are not truncated.
    const openIdx = trimmed.indexOf(" (");
    if (openIdx === -1) return undefined;
    locPart = trimmed.slice(openIdx + 2, -1);
  } else {
    locPart = trimmed.replace(/^at\s+(?:async\s+)?/, "");
  }

  const match = /^(.*?)(?:\?[^:]*)?:\d+:\d+$/.exec(locPart);
  if (!match) return undefined;

  let filePath = match[1]!.trim();
  if (!filePath || filePath.startsWith("node:") || filePath.startsWith("internal/")) {
    return undefined;
  }
  if (filePath.startsWith("file://")) {
    try {
      filePath = fileURLToPath(filePath);
    } catch {
      return undefined;
    }
  }
  if (!/\.(?:[cm]?[jt]sx?|mdx)$/i.test(filePath)) return undefined;
  return filePath;
}

function parentDirOfFile(filePath: string): string {
  if (/^[A-Za-z]:[\\/]/.test(filePath) || filePath.startsWith("\\\\")) {
    return win32.dirname(filePath);
  }
  return dirname(filePath);
}

/**
 * Extracts the first non-internal caller file's directory from a V8/Node stack trace,
 * supporting POSIX paths, Windows drive/UNC paths (`D:\...`, `\\server\...`), and `file://` URLs.
 */
export function extractCallerDirFromStack(
  stack: string | undefined,
  ignoredMarkers: readonly string[] = [],
  evalEntryDir?: string,
): string | undefined {
  if (!stack) return undefined;
  const lines = stack.split("\n").slice(1);
  for (const line of lines) {
    const filePath = extractStackFrameFile(line);
    if (!filePath) continue;
    const normalizedSlashes = filePath.replace(/\\/g, "/");
    if (isInternalCoreFrame(filePath)) {
      if (evalEntryDir && /\/eval\.[cm]?[jt]s$/i.test(normalizedSlashes)) {
        return evalEntryDir;
      }
      continue;
    }
    if (ignoredMarkers.some((marker) => normalizedSlashes.includes(marker))) {
      continue;
    }
    return parentDirOfFile(filePath);
  }
  return undefined;
}

export function detectCallerDirFromStack(
  stack: string,
  evalEntryDir?: string,
): string | undefined {
  return extractCallerDirFromStack(stack, [], evalEntryDir);
}

export function detectCallerDir(ignoredMarkers: readonly string[] = []): string | undefined {
  return extractCallerDirFromStack(new Error().stack, ignoredMarkers, getActiveEvalEntryDir());
}
